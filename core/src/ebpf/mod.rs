// SPDX-License-Identifier: GPL-3.0-or-later
//! Redirects connections inside the kernel, before they are opened. There are no firewall rules that
//! an app could notice or that Android could reset, and the redirect ends with the daemon.

pub mod programs;

use std::collections::HashSet;
use std::fs::File;
use std::io;
use std::marker::PhantomData;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;

use serde::Serialize;

use crate::apps::detect_api_level;
use crate::net::PROXY_PORT;
use programs::{build_connect4_prog, build_connect6_prog, build_sock_ops_prog, build_udp_sendmsg_prog, BpfInsn};

const ROOT_CGROUP: &str = "/sys/fs/cgroup";
const APPS_CGROUP: &str = "/sys/fs/cgroup/apps";

/// Commands of the `bpf` system call.
mod command {
    pub const MAP_CREATE: i32 = 0;
    pub const MAP_LOOKUP: i32 = 1;
    pub const MAP_UPDATE: i32 = 2;
    pub const MAP_DELETE: i32 = 3;
    pub const PROG_LOAD: i32 = 5;
    pub const PROG_ATTACH: i32 = 8;
    pub const PROG_DETACH: i32 = 9;
    pub const PROG_BY_ID: i32 = 13;
    pub const OBJECT_INFO: i32 = 15;
    pub const PROG_QUERY: i32 = 16;
    pub const LINK_CREATE: i32 = 28;
}

const HASH: u32 = 1;
const LRU_HASH: u32 = 9;

/// Lets several programs share one place.
const ALLOW_MULTI: u32 = 2;

/// The event in the kernel at which a program runs.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
enum Hook {
    SockOps = 3,
    Connect4 = 10,
    Connect6 = 11,
    SendUdp4 = 14,
    SendUdp6 = 15,
}

impl Hook {
    const ALL: [Self; 5] = [Self::SockOps, Self::Connect4, Self::Connect6, Self::SendUdp4, Self::SendUdp6];

    /// The name of our program there. Leftovers are recognized by it.
    fn program_name(self) -> &'static str {
        match self {
            Self::SockOps => "depurate_sops",
            Self::Connect4 => "depurate_conn4",
            Self::Connect6 => "depurate_conn6",
            Self::SendUdp4 => "depurate_udp4",
            Self::SendUdp6 => "depurate_udp6",
        }
    }
}

// The arguments of the system call. Their layout is part of the kernel's interface.

#[repr(C)]
struct MapCreate {
    kind: u32,
    key_size: u32,
    value_size: u32,
    max_entries: u32,
    flags: u32,
}

#[repr(C)]
struct MapEntry {
    map: u32,
    _pad: u32,
    key: u64,
    value: u64,
    flags: u64,
}

#[repr(C)]
struct ProgLoad {
    kind: u32,
    insn_count: u32,
    insns: u64,
    license: u64,
    log_level: u32,
    log_size: u32,
    log: u64,
    kernel_version: u32,
    flags: u32,
    name: [u8; 16],
    interface: u32,
    hook: u32,
}

#[repr(C)]
struct ProgAttach {
    cgroup: u32,
    program: u32,
    hook: u32,
    flags: u32,
}

#[repr(C)]
struct LinkCreate {
    program: u32,
    cgroup: u32,
    hook: u32,
    flags: u32,
}

#[repr(C)]
struct ProgQuery {
    cgroup: u32,
    hook: u32,
    query_flags: u32,
    attach_flags: u32,
    ids: u64,
    count: u32,
    _pad: u32,
}

#[repr(C)]
struct ProgById {
    id: u32,
    next_id: u32,
    flags: u32,
}

#[repr(C)]
struct ObjectInfo {
    object: u32,
    info_size: u32,
    info: u64,
}

const _: () = {
    assert!(size_of::<BpfInsn>() == 8 && size_of::<MapCreate>() == 20 && size_of::<MapEntry>() == 32);
    assert!(size_of::<ProgLoad>() == 72 && size_of::<ProgAttach>() == 16 && size_of::<LinkCreate>() == 16);
    assert!(size_of::<ProgQuery>() == 32 && size_of::<ProgById>() == 12 && size_of::<ObjectInfo>() == 16);
};

fn bpf<T>(command: i32, mut args: T) -> io::Result<(i32, T)> {
    // SAFETY: `args` has the layout that `command` expects, and the pointers in it are valid during the call.
    let result = unsafe { libc::syscall(libc::SYS_bpf, command, &raw mut args, size_of::<T>()) };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((result as i32, args))
}

/// For the commands that return a new descriptor.
fn bpf_open<T>(command: i32, args: T) -> io::Result<OwnedFd> {
    let (fd, _) = bpf(command, args)?;
    // SAFETY: the kernel just opened this descriptor for us.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn address_of<T: ?Sized>(value: *const T) -> u64 {
    value.cast::<()>() as usize as u64
}

fn number(fd: &impl AsRawFd) -> u32 {
    fd.as_raw_fd() as u32
}

/// A table shared with the programs in the kernel.
struct Map<K, V> {
    fd: OwnedFd,
    types: PhantomData<(K, V)>,
}

impl<K: Copy, V: Copy + Default> Map<K, V> {
    fn new(kind: u32, max_entries: u32) -> io::Result<Self> {
        let (key_size, value_size) = (size_of::<K>() as u32, size_of::<V>() as u32);
        let fd = bpf_open(command::MAP_CREATE, MapCreate { kind, key_size, value_size, max_entries, flags: 0 })?;
        Ok(Self { fd, types: PhantomData })
    }

    fn entry(&self, key: &K, value: u64) -> MapEntry {
        MapEntry { map: number(&self.fd), _pad: 0, key: address_of(key), value, flags: 0 }
    }

    fn get(&self, key: K) -> Option<V> {
        let mut value = V::default();
        bpf(command::MAP_LOOKUP, self.entry(&key, address_of(&raw mut value))).ok()?;
        Some(value)
    }

    fn insert(&self, key: K, value: V) -> io::Result<()> {
        bpf(command::MAP_UPDATE, self.entry(&key, address_of(&value))).map(drop)
    }

    fn remove(&self, key: K) {
        // It may be gone already.
        let _ = bpf(command::MAP_DELETE, self.entry(&key, 0));
    }
}

/// Where a redirected connection was going.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OriginalTarget {
    pub family: u32,
    pub port_be: u16,
    pub pad: u16,
    pub addr: [u8; 16],
}

impl OriginalTarget {
    pub fn to_socket_addr(self) -> Option<SocketAddr> {
        let [a, b, c, d, ..] = self.addr;
        let ip = match self.family as i32 {
            libc::AF_INET => IpAddr::from([a, b, c, d]),
            libc::AF_INET6 => Ipv6Addr::from(self.addr).to_canonical(),
            _ => return None,
        };
        let port = u16::from_be(self.port_be);
        let is_usable = port != 0 && !ip.is_loopback() && !ip.is_unspecified();
        is_usable.then_some(SocketAddr::new(ip, port))
    }
}

/// How the proxy recognizes a connection.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PortKey {
    pub family: u32,
    pub local_port: u32,
}

/// Hands a program to the kernel, which checks it. An error carries the end of its explanation.
fn load_program(hook: Hook, insns: &[BpfInsn]) -> Result<OwnedFd, String> {
    const SOCK_OPS: u32 = 13;
    const CGROUP_SOCK_ADDR: u32 = 18;
    let mut name = [0; 16];
    name[..hook.program_name().len()].copy_from_slice(hook.program_name().as_bytes());
    let (kind, hook_number) = match hook {
        Hook::SockOps => (SOCK_OPS, 0),
        _ => (CGROUP_SOCK_ADDR, hook as u32),
    };
    let load = |log: &mut [u8]| {
        let program = ProgLoad {
            kind,
            insn_count: insns.len() as u32,
            insns: address_of(insns),
            license: address_of(c"GPL"),
            log_level: u32::from(!log.is_empty()),
            log_size: log.len() as u32,
            log: if log.is_empty() { 0 } else { address_of(log) },
            kernel_version: 0,
            flags: 0,
            name,
            interface: 0,
            hook: hook_number,
        };
        bpf_open(command::PROG_LOAD, program)
    };
    // The explanation costs time, so it is only asked for when something is wrong.
    let error = match load(&mut []) {
        Ok(program) => return Ok(program),
        Err(e) => e,
    };
    let mut log = vec![0; 8192];
    if let Ok(program) = load(&mut log) {
        return Ok(program);
    }
    let log = String::from_utf8_lossy(log.split(|&b| b == 0).next().unwrap_or_default()).into_owned();
    let lines: Vec<&str> = log.trim().lines().collect();
    let reason = lines[lines.len().saturating_sub(4)..].join(" | ");
    Err(format!("load {}: {error}: {reason}", hook.program_name()))
}

struct Attachment {
    hook: Hook,
    program: OwnedFd,
    /// Ends the attachment when it is closed, also when the daemon is killed. Linux before 5.7 lacks it.
    link: Option<OwnedFd>,
}

fn attach_args(cgroup: &File, program: &OwnedFd, hook: Hook, flags: u32) -> ProgAttach {
    ProgAttach { cgroup: number(cgroup), program: number(program), hook: hook as u32, flags }
}

fn try_attach(cgroup: &File, program: &OwnedFd, hook: Hook) -> io::Result<Option<OwnedFd>> {
    let link = LinkCreate { program: number(program), cgroup: number(cgroup), hook: hook as u32, flags: 0 };
    match bpf_open(command::LINK_CREATE, link) {
        Ok(link) => Ok(Some(link)),
        Err(_) => bpf(command::PROG_ATTACH, attach_args(cgroup, program, hook, ALLOW_MULTI)).map(|_| None),
    }
}

fn attach(cgroup: &File, program: OwnedFd, hook: Hook) -> Result<Attachment, String> {
    let link = try_attach(cgroup, &program, hook).map_err(|e| format!("attach {}: {e}", hook.program_name()))?;
    Ok(Attachment { hook, program, link })
}

/// Whether Android leaves these hooks to others. Since Android 15 its network service (`netd`) attaches
/// programs of its own there, and only when nobody shares the place. Sharing it anyway works until `netd`
/// starts again. Then it crashes each time, and the phone restarts forever.
pub fn hooks_are_free(api_level: u32) -> bool {
    const ANDROID_15: u32 = 35;
    (1..ANDROID_15).contains(&api_level)
}

/// The numbers of the programs at a hook.
fn attached_programs(cgroup: &File, hook: Hook) -> io::Result<Vec<u32>> {
    let mut ids = vec![0u32; 64];
    let query = ProgQuery {
        cgroup: number(cgroup),
        hook: hook as u32,
        query_flags: 0,
        attach_flags: 0,
        ids: address_of(ids.as_mut_slice()),
        count: ids.len() as u32,
        _pad: 0,
    };
    let (_, query) = bpf(command::PROG_QUERY, query)?;
    ids.truncate(query.count as usize);
    Ok(ids)
}

fn program_by_id(id: u32) -> io::Result<OwnedFd> {
    bpf_open(command::PROG_BY_ID, ProgById { id, next_id: 0, flags: 0 })
}

fn is_our_program(program: &OwnedFd) -> bool {
    /// Where the name starts in the kernel's `bpf_prog_info`.
    const NAME: usize = 64;
    let mut info = [0u64; (NAME + 16) / 8];
    let info_size = size_of_val(&info) as u32;
    let query = ObjectInfo { object: number(program), info_size, info: address_of(&raw mut info) };
    bpf(command::OBJECT_INFO, query).is_ok()
        && info[NAME / 8..].iter().flat_map(|part| part.to_ne_bytes()).take(9).eq(*b"depurate_")
}

/// Removes programs of a daemon that was killed on a kernel without links. They would send the apps to
/// a proxy that no longer exists. Must not run while a daemon does.
pub fn detach_leftovers() {
    let Some(cgroup) = detect_cgroup().and_then(|path| File::open(path).ok()) else { return };
    for hook in Hook::ALL {
        let ids = attached_programs(&cgroup, hook).unwrap_or_default();
        for program in ids.into_iter().filter_map(|id| program_by_id(id).ok()).filter(is_our_program) {
            match bpf(command::PROG_DETACH, attach_args(&cgroup, &program, hook, 0)) {
                Ok(_) => eprintln!("[depurate] removed the leftover program {}", hook.program_name()),
                Err(e) => eprintln!("[depurate] removing the leftover program {} failed: {e}", hook.program_name()),
            }
        }
    }
}

/// The cgroup folder that contains all apps.
fn detect_cgroup() -> Option<&'static str> {
    let (apps, root) = (Path::new(APPS_CGROUP), Path::new(ROOT_CGROUP));
    let has_apps = |folder: &Path| {
        let mut entries = folder.read_dir().into_iter().flatten().flatten();
        entries.any(|entry| entry.file_name().to_string_lossy().starts_with("uid_"))
    };
    if apps.is_dir() && (has_apps(apps) || !has_apps(root)) {
        return Some(APPS_CGROUP);
    }
    root.is_dir().then_some(ROOT_CGROUP)
}

pub struct EbpfManager {
    cgroup_path: &'static str,
    cgroup: File,
    uid_map: Map<u32, u32>,
    uids: HashSet<u32>,
    /// Where each connection was going, by its local port. Missing on kernels that do not allow it. Then
    /// the proxy uses the server name in the TLS handshake.
    targets: Option<Map<PortKey, OriginalTarget>>,
    attachments: Vec<Attachment>,
    ipv6: bool,
}

impl EbpfManager {
    pub fn attach(uids: &[u32], proxy_port: u16, ipv6: bool) -> Result<Self, String> {
        if !hooks_are_free(detect_api_level()) {
            return Err("this Android version needs the eBPF hooks itself".into());
        }
        // Before Linux 5.11, maps count towards the limit for locked memory.
        let unlimited = libc::rlimit { rlim_cur: libc::RLIM_INFINITY, rlim_max: libc::RLIM_INFINITY };
        // SAFETY: the pointer is valid. If this fails, creating the maps reports it.
        unsafe { libc::setrlimit(libc::RLIMIT_MEMLOCK, &unlimited) };

        let cgroup_path = detect_cgroup().ok_or("cgroup v2 mount not found (/sys/fs/cgroup)")?;
        let cgroup = File::open(cgroup_path).map_err(|e| format!("open {cgroup_path}: {e}"))?;
        let uid_map = Map::new(HASH, 256).map_err(|e| format!("create map: {e}"))?;
        let mut manager =
            Self { cgroup_path, cgroup, uid_map, uids: HashSet::new(), targets: None, attachments: Vec::new(), ipv6 };
        manager.sync_uids(uids)?;

        let uid_map = manager.uid_map.fd.as_raw_fd();
        let connect4 = |cookies| load_program(Hook::Connect4, &build_connect4_prog(uid_map, cookies, proxy_port));
        // Linux 5.10 refuses socket cookies here.
        let cookies = Map::<u64, OriginalTarget>::new(LRU_HASH, 4096).ok();
        let with_cookies = cookies.and_then(|map| Some((connect4(Some(map.fd.as_raw_fd())).ok()?, map)));
        let (connect4, cookies) = match with_cookies {
            Some((program, map)) => (program, Some(map)),
            None => (connect4(None)?, None),
        };
        let cookie_map = cookies.as_ref().map(|map| map.fd.as_raw_fd());
        let connect6 = build_connect6_prog(uid_map, cookie_map, proxy_port, ipv6);
        let send_udp = build_udp_sendmsg_prog(uid_map);
        // Everything is loaded before anything is attached, so the redirect is never half in place.
        let programs = [
            (Hook::Connect4, connect4),
            (Hook::Connect6, load_program(Hook::Connect6, &connect6)?),
            (Hook::SendUdp4, load_program(Hook::SendUdp4, &send_udp)?),
            (Hook::SendUdp6, load_program(Hook::SendUdp6, &send_udp)?),
        ];
        for (hook, program) in programs {
            manager.attachments.push(attach(&manager.cgroup, program, hook)?);
        }
        if let Some(cookie_map) = cookie_map {
            manager.note_targets(cookie_map);
        }
        Ok(manager)
    }

    /// Works without this too, only less precisely.
    fn note_targets(&mut self, cookie_map: i32) {
        let Ok(targets) = Map::new(LRU_HASH, 4096) else { return };
        let program = build_sock_ops_prog(cookie_map, targets.fd.as_raw_fd());
        let attached = load_program(Hook::SockOps, &program).and_then(|p| attach(&self.cgroup, p, Hook::SockOps));
        match attached {
            Ok(attachment) => {
                self.attachments.push(attachment);
                self.targets = Some(targets);
            }
            Err(e) => debug!("original targets stay unknown: {e}"),
        }
    }

    /// Redirects exactly these apps from now on.
    pub fn sync_uids(&mut self, uids: &[u32]) -> Result<(), String> {
        let wanted: HashSet<u32> = uids.iter().copied().collect();
        self.uids.difference(&wanted).for_each(|&uid| self.uid_map.remove(uid));
        for &uid in wanted.difference(&self.uids) {
            self.uid_map.insert(uid, 1).map_err(|e| format!("update map: {e}"))?;
        }
        self.uids = wanted;
        Ok(())
    }

    /// Where the connection from this address was going. Each is asked for only once.
    pub fn take_target(&self, peer: SocketAddr) -> Option<SocketAddr> {
        let targets = self.targets.as_ref()?;
        let mut families = [libc::AF_INET, libc::AF_INET6];
        if peer.ip().to_canonical().is_ipv6() {
            families.reverse();
        }
        families.into_iter().find_map(|family| {
            let key = PortKey { family: family as u32, local_port: peer.port().into() };
            let target = targets.get(key)?;
            targets.remove(key);
            target.to_socket_addr()
        })
    }

    pub fn redirects_ipv6(&self) -> bool {
        self.ipv6
    }
}

impl std::fmt::Display for EbpfManager {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let Self { cgroup_path, uids, targets, .. } = self;
        write!(f, "{cgroup_path} (cookie_helper={}, uids={})", targets.is_some(), uids.len())
    }
}

impl Drop for EbpfManager {
    fn drop(&mut self) {
        for Attachment { hook, program, link } in &self.attachments {
            if link.is_none() {
                let _ = bpf(command::PROG_DETACH, attach_args(&self.cgroup, program, *hook, 0));
            }
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct EbpfCheckReport {
    pub supported: bool,
    pub cgroup_path: String,
    pub cookie_helper: bool,
    pub detail: String,
}

/// Finds out whether the kernel supports all this, by attaching for a moment without any apps.
pub fn probe_ebpf() -> EbpfCheckReport {
    let result = EbpfManager::attach(&[], PROXY_PORT, true);
    let cookie_helper = result.as_ref().is_ok_and(|manager| manager.targets.is_some());
    EbpfCheckReport {
        supported: result.is_ok(),
        cgroup_path: detect_cgroup().unwrap_or_default().into(),
        cookie_helper,
        detail: match result {
            Err(e) => e,
            Ok(_) if cookie_helper => "eBPF cgroup/sock_addr + sock_ops verified and auto-detached".into(),
            Ok(_) => "eBPF cgroup/sock_addr verified (cookie-free SNI passthrough mode) and auto-detached".into(),
        },
    }
}
