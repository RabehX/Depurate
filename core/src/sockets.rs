//! Kernel socket queries: where a redirected connection was going, and closing old connections.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

use tokio::net::TcpStream;

const NETLINK_SOCK_DIAG: libc::c_int = 4;
const SOCK_DIAG_BY_FAMILY: u16 = 20;
const SOCK_DESTROY: u16 = 21;
const NLM_F_REQUEST: u16 = 0x01;
const NLM_F_ACK: u16 = 0x04;
const NLM_F_DUMP: u16 = 0x300;
const NLMSG_ERROR: u16 = 2;
const NLMSG_DONE: u16 = 3;
/// Every TCP state with a connection behind it, one bit each.
const CONNECTED_STATES: u32 = (1 << 1) | (1 << 2) | (1 << 3) | (1 << 4) | (1 << 5) | (1 << 8) | (1 << 9) | (1 << 11);
const SO_ORIGINAL_DST: libc::c_int = 80;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NlMsgHdr {
    pub nlmsg_len: u32,
    pub nlmsg_type: u16,
    pub nlmsg_flags: u16,
    pub nlmsg_seq: u32,
    pub nlmsg_pid: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct InetDiagSockId {
    pub idiag_sport: u16,
    pub idiag_dport: u16,
    pub idiag_src: [u32; 4],
    pub idiag_dst: [u32; 4],
    pub idiag_if: u32,
    pub idiag_cookie: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct InetDiagReqV2 {
    pub sdiag_family: u8,
    pub sdiag_protocol: u8,
    pub idiag_ext: u8,
    pub pad: u8,
    pub idiag_states: u32,
    pub id: InetDiagSockId,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct InetDiagMsg {
    pub idiag_family: u8,
    pub idiag_state: u8,
    pub idiag_timer: u8,
    pub idiag_retrans: u8,
    pub id: InetDiagSockId,
    pub idiag_expires: u32,
    pub idiag_rqueue: u32,
    pub idiag_wqueue: u32,
    pub idiag_uid: u32,
    pub idiag_inode: u32,
}

const HEADER: usize = size_of::<NlMsgHdr>();

/// Closes the HTTPS connections these apps already have, so they reconnect through the proxy.
pub fn destroy_target_sockets(uids: &[u32]) -> usize {
    if uids.is_empty() {
        return 0;
    }
    let Ok(socket) = Netlink::open() else { return 0 };
    let mut seq = 0;
    let mut targets = Vec::new();
    for family in [libc::AF_INET as u8, libc::AF_INET6 as u8] {
        seq += 1;
        if socket.send(&build_sock_diag_dump_msg(family, seq)).is_err() {
            continue;
        }
        for _ in 0..32 {
            let Ok(reply) = socket.receive() else { break };
            let (found, done) = parse_diag_tcp443_matches(&reply, uids);
            targets.extend(found);
            if done {
                break;
            }
        }
    }
    let mut destroyed = 0;
    for (family, state, id) in targets {
        seq += 1;
        if socket.send(&build_sock_destroy_msg(family, state, id, seq)).is_err() {
            continue;
        }
        match socket.receive().ok().and_then(|reply| parse_error_code(&reply)) {
            Some(0) => destroyed += 1,
            // This kernel cannot do it, so the rest would fail too.
            Some(code) if code == -libc::EOPNOTSUPP || code == -libc::EPERM => break,
            _ => {}
        }
    }
    destroyed
}

struct Netlink(OwnedFd);

impl Netlink {
    fn open() -> io::Result<Self> {
        // SAFETY: the returned descriptor is checked and owned by nobody else.
        let socket = unsafe {
            let fd = libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, NETLINK_SOCK_DIAG);
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            OwnedFd::from_raw_fd(fd)
        };
        let timeout = libc::timeval { tv_sec: 0, tv_usec: 400_000 };
        let (value, size) = (&raw const timeout, size_of::<libc::timeval>() as libc::socklen_t);
        // SAFETY: `value` points to a timeval of `size` bytes.
        unsafe { libc::setsockopt(socket.as_raw_fd(), libc::SOL_SOCKET, libc::SO_RCVTIMEO, value.cast(), size) };
        Ok(Self(socket))
    }

    fn send(&self, message: &[u8]) -> io::Result<()> {
        // SAFETY: the pointer and length describe `message`.
        let sent = unsafe { libc::send(self.0.as_raw_fd(), message.as_ptr().cast(), message.len(), 0) };
        if sent < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn receive(&self) -> io::Result<Vec<u8>> {
        let mut buf = vec![0u8; 32 * 1024];
        // SAFETY: the pointer and length describe `buf`.
        let received = unsafe { libc::recv(self.0.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
        if received <= 0 {
            return Err(io::Error::last_os_error());
        }
        buf.truncate(received as usize);
        Ok(buf)
    }
}

pub fn build_sock_diag_dump_msg(family: u8, seq: u32) -> Vec<u8> {
    let flags = NLM_F_REQUEST | NLM_F_DUMP;
    diag_message(SOCK_DIAG_BY_FAMILY, flags, seq, family, CONNECTED_STATES, InetDiagSockId::default())
}

pub fn build_sock_destroy_msg(family: u8, state: u8, id: InetDiagSockId, seq: u32) -> Vec<u8> {
    let states = 1u32.checked_shl(state.into()).unwrap_or(CONNECTED_STATES);
    diag_message(SOCK_DESTROY, NLM_F_REQUEST | NLM_F_ACK, seq, family, states, id)
}

fn diag_message(kind: u16, flags: u16, seq: u32, family: u8, idiag_states: u32, id: InetDiagSockId) -> Vec<u8> {
    let nlmsg_len = (HEADER + size_of::<InetDiagReqV2>()) as u32;
    let header = NlMsgHdr { nlmsg_len, nlmsg_type: kind, nlmsg_flags: flags, nlmsg_seq: seq, nlmsg_pid: 0 };
    let sdiag_protocol = libc::IPPROTO_TCP as u8;
    let request = InetDiagReqV2 { sdiag_family: family, sdiag_protocol, idiag_states, id, ..Default::default() };
    [as_bytes(&header), as_bytes(&request)].concat()
}

// The sizes the kernel uses. They also show that the fields fill the structures without padding.
const _: () =
    assert!(size_of::<NlMsgHdr>() == 16 && size_of::<InetDiagSockId>() == 48 && size_of::<InetDiagReqV2>() == 56);

/// The raw bytes of a kernel structure.
fn as_bytes<T: Copy>(value: &T) -> &[u8] {
    // SAFETY: used only for the `repr(C)` structures above, which have no padding.
    unsafe { std::slice::from_raw_parts(std::ptr::from_ref(value).cast(), size_of::<T>()) }
}

/// Copies a kernel structure out of `buf`, if it fits.
fn read_at<T: Copy>(buf: &[u8], offset: usize) -> Option<T> {
    let bytes = buf.get(offset..offset.checked_add(size_of::<T>())?)?;
    // SAFETY: `bytes` has the right size, and every bit pattern is valid for the structures above.
    Some(unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast()) })
}

/// Finds HTTPS connections of these apps in a kernel reply, and says whether it was the last reply.
pub fn parse_diag_tcp443_matches(buf: &[u8], uids: &[u32]) -> (Vec<(u8, u8, InetDiagSockId)>, bool) {
    let mut found = Vec::new();
    let mut offset = 0;
    while let Some(header) = read_at::<NlMsgHdr>(buf, offset) {
        let len = header.nlmsg_len as usize;
        if len < HEADER || len > buf.len() - offset {
            break;
        }
        if matches!(header.nlmsg_type, NLMSG_DONE | NLMSG_ERROR) {
            return (found, true);
        }
        if header.nlmsg_type == SOCK_DIAG_BY_FAMILY {
            let socket = read_at::<InetDiagMsg>(&buf[..offset + len], offset + HEADER);
            let wanted = socket.filter(|s| u16::from_be(s.id.idiag_dport) == 443 && uids.contains(&s.idiag_uid));
            found.extend(wanted.map(|s| (s.idiag_family, s.idiag_state, s.id)));
        }
        offset += len.next_multiple_of(4);
    }
    (found, false)
}

fn parse_error_code(reply: &[u8]) -> Option<i32> {
    let is_error = read_at::<NlMsgHdr>(reply, 0)?.nlmsg_type == NLMSG_ERROR;
    read_at(reply, HEADER).filter(|_| is_error)
}

/// Where a connection was going before the firewall redirected it here.
pub fn original_destination(stream: &TcpStream) -> Option<SocketAddr> {
    let fd = stream.as_raw_fd();
    let v4 = || {
        let addr: libc::sockaddr_in = socket_option(fd, libc::SOL_IP, SO_ORIGINAL_DST)?;
        let ip = Ipv4Addr::from(u32::from_be(addr.sin_addr.s_addr));
        Some(SocketAddr::new(IpAddr::V4(ip), u16::from_be(addr.sin_port)))
    };
    let v6 = || {
        let addr: libc::sockaddr_in6 = socket_option(fd, libc::SOL_IPV6, SO_ORIGINAL_DST)?;
        let ip = Ipv6Addr::from(addr.sin6_addr.s6_addr).to_canonical();
        Some(SocketAddr::new(ip, u16::from_be(addr.sin6_port)))
    };
    let is_remote = |addr: &SocketAddr| !addr.ip().is_loopback() && !addr.ip().is_unspecified() && addr.port() != 0;
    v4().filter(is_remote).or_else(|| v6().filter(is_remote))
}

fn socket_option<T: Copy>(fd: libc::c_int, level: libc::c_int, name: libc::c_int) -> Option<T> {
    // SAFETY: `T` is a C socket address, for which all zeroes is valid, and `len` is its size.
    unsafe {
        let mut value: T = std::mem::zeroed();
        let mut len = size_of::<T>() as libc::socklen_t;
        (libc::getsockopt(fd, level, name, (&raw mut value).cast(), &mut len) == 0).then_some(value)
    }
}
