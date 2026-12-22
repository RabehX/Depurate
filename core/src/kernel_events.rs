//! Waits for the kernel to report changes, so nothing has to be checked over and over.

use std::ffi::CString;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::time::Duration;

use tokio::io::unix::AsyncFd;

/// Changes to interfaces, addresses and routes, for IPv4 and IPv6.
const NETWORK_GROUPS: u32 = 0x1 | 0x10 | 0x40 | 0x100 | 0x400;

/// Reports when the device moves between Wi-Fi and mobile data, or gets a new address.
pub struct NetworkEvents(AsyncFd<OwnedFd>);

impl NetworkEvents {
    pub fn new() -> io::Result<Self> {
        // SAFETY: the descriptor is checked before use, and `address` is a valid netlink address.
        let socket = unsafe {
            let flags = libc::SOCK_RAW | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC;
            let socket = own(libc::socket(libc::AF_NETLINK, flags, libc::NETLINK_ROUTE))?;
            let mut address: libc::sockaddr_nl = std::mem::zeroed();
            address.nl_family = libc::AF_NETLINK as libc::sa_family_t;
            address.nl_groups = NETWORK_GROUPS;
            let size = size_of::<libc::sockaddr_nl>() as libc::socklen_t;
            if libc::bind(socket.as_raw_fd(), (&raw const address).cast(), size) < 0 {
                return Err(io::Error::last_os_error());
            }
            socket
        };
        watched(socket).map(Self)
    }

    /// Waits for a change, and for the others that usually come right after it.
    pub async fn changed(&self) -> io::Result<()> {
        let mut buf = [0u8; 8192];
        read_some(&self.0, &mut buf).await?;
        tokio::time::sleep(Duration::from_millis(80)).await;
        while read_now(&self.0, &mut buf).is_ok() {}
        Ok(())
    }
}

pub const NEW_FILES: u32 = libc::IN_CREATE | libc::IN_MOVED_TO;
pub const CHANGED_FILES: u32 = NEW_FILES | libc::IN_CLOSE_WRITE;

/// Something that happened in a watched folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderEvent {
    pub watch: i32,
    pub name: Option<String>,
}

/// Reports new and changed files in folders.
pub struct FolderEvents(AsyncFd<OwnedFd>);

impl FolderEvents {
    pub fn new() -> io::Result<Self> {
        // SAFETY: the descriptor is checked before use.
        let inotify = unsafe { own(libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC))? };
        watched(inotify).map(Self)
    }

    /// Watches a folder and returns the number its events will carry.
    pub fn watch(&self, folder: &Path, events: u32) -> io::Result<i32> {
        let path = CString::new(folder.as_os_str().as_bytes())?;
        // SAFETY: `path` is a valid C string.
        let watch = unsafe { libc::inotify_add_watch(self.0.as_raw_fd(), path.as_ptr(), events | libc::IN_ONLYDIR) };
        if watch < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(watch)
    }

    pub fn unwatch(&self, watch: i32) {
        // SAFETY: a number that is no longer valid only causes an error, which does not matter.
        unsafe { libc::inotify_rm_watch(self.0.as_raw_fd(), watch as _) };
    }

    pub async fn next(&self) -> io::Result<Vec<FolderEvent>> {
        let mut buf = [0u8; 4096];
        let len = read_some(&self.0, &mut buf).await?;
        Ok(parse_folder_events(&buf[..len]))
    }
}

pub fn parse_folder_events(mut buf: &[u8]) -> Vec<FolderEvent> {
    const HEADER: usize = size_of::<libc::inotify_event>();
    let mut events = Vec::new();
    while let Some((header, rest)) = buf.split_at_checked(HEADER) {
        // SAFETY: `header` has the right size, and any bytes are valid for this plain structure.
        let event = unsafe { header.as_ptr().cast::<libc::inotify_event>().read_unaligned() };
        let Some((name, rest)) = rest.split_at_checked(event.len as usize) else { break };
        // Names are filled up with zeroes.
        let name = name.split(|&b| b == 0).next().filter(|name| !name.is_empty());
        let name = name.map(|name| String::from_utf8_lossy(name).into_owned());
        events.push(FolderEvent { watch: event.wd, name });
        buf = rest;
    }
    events
}

unsafe fn own(fd: libc::c_int) -> io::Result<OwnedFd> {
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(OwnedFd::from_raw_fd(fd))
}

/// Lets the runtime wake us when there is something to read.
fn watched(fd: OwnedFd) -> io::Result<AsyncFd<OwnedFd>> {
    // SAFETY: an `OwnedFd` stays open, and stays the same, for as long as it exists.
    Ok(unsafe { AsyncFd::register(fd) }?)
}

async fn read_some(fd: &AsyncFd<OwnedFd>, buf: &mut [u8]) -> io::Result<usize> {
    loop {
        let mut ready = fd.readable().await?;
        if let Ok(result) = ready.try_io(|fd| read_now(fd, buf)) {
            return result;
        }
    }
}

fn read_now(fd: &AsyncFd<OwnedFd>, buf: &mut [u8]) -> io::Result<usize> {
    // SAFETY: the pointer and length describe `buf`.
    let len = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
    if len >= 0 {
        return Ok(len as usize);
    }
    match io::Error::last_os_error() {
        // So many changes at once that the kernel dropped some. That is still a change.
        e if e.raw_os_error() == Some(libc::ENOBUFS) => Ok(0),
        e => Err(e),
    }
}
