//! Accepts the apps' redirected connections and decides what happens to each.
//!
//! Only connections to YouTube's API are decrypted. All others are passed on byte for byte.

mod client_hello;
mod facts;
mod headers;
mod requests;
mod responses;
mod watch;

use std::fs::File;
use std::io::{BufReader, Cursor, ErrorKind};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Duration;

use socket2::{Domain, SockRef, Socket, TcpKeepalive, Type};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::time::{sleep, timeout};
use tokio_rustls::TlsAcceptor;

use crate::config::ca_dir;
use crate::daemon::DaemonState;
use crate::http_client::{is_blocked_ip, ring_provider, SafePublicResolver};
use crate::mutator::Policy;
use crate::sockets::original_destination;

use client_hello::{parse_sni_from_client_hello, read_client_hello};
use requests::serve_http;

#[cfg(test)]
pub mod testing {
    pub use super::client_hello::{parse_sni_from_client_hello, read_client_hello};
    pub use super::facts::Facts;
    pub use super::headers::*;
    pub use super::requests::serve_http;
    pub use super::tls_acceptor;
    pub use super::watch::WatchPage;
}

pub const MAX_CONNECTIONS: usize = 256;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SniAction {
    /// Player data packed together with video, which cannot be edited. The app then asks for each separately.
    DropOnesie,
    DropAd,
    /// Decrypt it and look at each request.
    Filter,
    Passthrough,
}

/// Decides by the server's name. `policy` is `None` while paused.
pub fn classify_sni(host: &str, policy: Option<&Policy>) -> SniAction {
    let Some(policy) = policy else { return SniAction::Passthrough };
    let (cfg, rules) = (&policy.cfg, &policy.rules);
    let is_in = |hosts: &[String]| hosts.iter().any(|known| known.eq_ignore_ascii_case(host));
    let is_video_host = || host.to_ascii_lowercase().ends_with(".googlevideo.com");
    if policy.strip_onesie && is_in(&rules.onesie_block_hosts) {
        SniAction::DropOnesie
    } else if cfg.playback.block_ads && is_in(&rules.ad_block_hosts) {
        SniAction::DropAd
    } else if (policy.strip_onesie && is_video_host())
        || is_in(&rules.intercept_hosts)
        || (cfg.privacy.ghost_mode && is_in(&rules.ghost_hosts))
    {
        SniAction::Filter
    } else {
        SniAction::Passthrough
    }
}

/// Runs work that takes CPU time away from the thread that moves the data. If it crashes, only the one
/// message it was working on stays unedited.
async fn isolated<T: Send + 'static>(what: &str, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let result = tokio::task::spawn_blocking(work).await;
    result.map_err(|e| eprintln!("[depurate] {what} crashed, so it is passed on unchanged: {e}")).ok()
}

/// Listens on the device itself only, never on the network. Also says whether IPv6 works.
pub fn bind_loopback_listeners(port: u16) -> Result<(Vec<TcpListener>, String, bool), String> {
    let listen = |addr: SocketAddr| -> std::io::Result<TcpListener> {
        let socket = Socket::new(Domain::for_address(addr), Type::STREAM, None)?;
        socket.set_reuse_address(true)?;
        if addr.is_ipv6() {
            socket.set_only_v6(true)?;
        }
        socket.bind(&addr.into())?;
        socket.listen(256)?;
        socket.set_nonblocking(true)?;
        TcpListener::from_std(socket.into())
    };
    let v4 = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut listeners = vec![listen(v4).map_err(|e| format!("listen on {v4}: {e}"))?];
    listeners.extend(listen((Ipv6Addr::LOCALHOST, port).into()));
    let addrs = listeners.iter().filter_map(|listener| listener.local_addr().ok());
    let addrs = addrs.map(|addr| addr.to_string()).collect::<Vec<_>>().join("+");
    let has_ipv6 = listeners.len() > 1;
    Ok((listeners, addrs, has_ipv6))
}

pub fn tls_acceptor(cert_path: &Path, key_path: &Path) -> Result<TlsAcceptor, String> {
    let open = |path: &Path| File::open(path).map(BufReader::new).map_err(|e| format!("open {}: {e}", path.display()));
    let certs = rustls_pemfile::certs(&mut open(cert_path)?).collect::<Result<Vec<_>, _>>();
    let key = rustls_pemfile::private_key(&mut open(key_path)?).map_err(|e| format!("parse key: {e}"))?;
    let config = rustls::ServerConfig::builder_with_provider(ring_provider()).with_safe_default_protocol_versions();
    let mut config = config
        .map_err(|e| format!("TLS versions: {e}"))?
        .with_no_client_auth()
        .with_single_cert(
            certs.map_err(|e| format!("parse cert: {e}"))?,
            key.ok_or("leaf.key contains no private key")?,
        )
        .map_err(|e| format!("load cert/key: {e}"))?;
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Arc::new(config).into())
}

/// The proxy, shared by its listeners.
#[derive(Clone)]
pub struct Proxy {
    tls: TlsAcceptor,
    free_slots: Arc<Semaphore>,
    state: Arc<DaemonState>,
}

impl Proxy {
    pub fn new(state: Arc<DaemonState>) -> Result<Self, String> {
        let tls = tls_acceptor(&ca_dir().join("leaf.crt"), &ca_dir().join("leaf.key"))?;
        Ok(Self { tls, free_slots: Arc::new(Semaphore::new(MAX_CONNECTIONS)), state })
    }

    /// Accepts connections forever.
    pub async fn accept(self, listener: TcpListener) {
        loop {
            let Ok((client, peer)) = listener.accept().await else {
                sleep(Duration::from_millis(50)).await;
                continue;
            };
            // Redirected connections keep the device's own address, so they are not always local.
            let is_expected = peer.ip().is_loopback() || original_destination(&client).is_some();
            let Some(slot) = Arc::clone(&self.free_slots).try_acquire_owned().ok().filter(|_| is_expected) else {
                continue;
            };
            let proxy = self.clone();
            tokio::spawn(async move {
                proxy.handle(client, peer).await;
                drop(slot);
            });
        }
    }

    async fn handle(&self, mut client: TcpStream, peer: SocketAddr) {
        let state = &self.state;
        set_up(&client);
        let target = state.routing.original_destination(peer).or_else(|| original_destination(&client));
        let Some(hello) = read_client_hello(&mut client).await else { return };
        let host = parse_sni_from_client_hello(&hello);
        let is_tls = hello[0] == 0x16;
        if host.is_none() && is_tls {
            state.stats.sni_parse_misses.fetch_add(1, Relaxed);
            warn_rarely!("no server name in a TLS connection to {target:?}; passing it on");
        }
        let policy = state.active_policy();
        let action = host.as_deref().map_or(SniAction::Passthrough, |host| classify_sni(host, policy.as_deref()));
        debug!("connection from port {} to {target:?}, host {host:?}: {action:?}", peer.port());
        match (action, host) {
            (SniAction::DropOnesie, _) => {}
            (SniAction::DropAd, _) => {
                state.stats.ads_blocked.fetch_add(1, Relaxed);
            }
            (SniAction::Filter, Some(host)) => self.filter(client, hello, host).await,
            (_, host) => pass_on(client, &hello, target, host.as_deref(), state).await,
        }
    }

    async fn filter(&self, client: TcpStream, hello: Vec<u8>, host: String) {
        // The app must trust the certificate before it sees it.
        self.state.attach_apps().await;
        let (read, write) = client.into_split();
        let client = tokio::io::join(Cursor::new(hello).chain(read), write);
        match timeout(Duration::from_secs(10), self.tls.accept(client)).await {
            Ok(Ok(stream)) => serve_http(stream, host, Arc::clone(&self.state)).await,
            // The app closed the connection, which it does all the time.
            Ok(Err(e))
                if matches!(
                    e.kind(),
                    ErrorKind::BrokenPipe | ErrorKind::ConnectionReset | ErrorKind::UnexpectedEof
                ) => {}
            Ok(Err(e)) => warn_rarely!("TLS with the app failed for {host}: {e}"),
            Err(_) => warn_rarely!("TLS with the app took too long for {host}"),
        }
    }
}

fn set_up(stream: &TcpStream) {
    let keepalive =
        TcpKeepalive::new().with_time(Duration::from_secs(30)).with_interval(Duration::from_secs(10)).with_retries(3);
    // The connection works without these too, only less well.
    let _ = stream.set_nodelay(true);
    let _ = SockRef::from(stream).set_tcp_keepalive(&keepalive);
}

/// Connects the app to its server and copies the data both ways without looking at it.
async fn pass_on(
    mut client: TcpStream,
    hello: &[u8],
    target: Option<SocketAddr>,
    host: Option<&str>,
    state: &DaemonState,
) {
    state.stats.passthrough_conns.fetch_add(1, Relaxed);
    let targets = match (target, host) {
        (Some(target), _) if is_blocked_ip(target.ip()) => Vec::new(),
        (Some(target), _) => vec![target],
        (None, Some(host)) => SafePublicResolver::resolve_host(host).await.unwrap_or_default(),
        (None, None) => Vec::new(),
    };
    for mut addr in targets {
        if target.is_none() {
            addr.set_port(443);
        }
        let Ok(Ok(mut server)) = timeout(CONNECT_TIMEOUT, TcpStream::connect(addr)).await else { continue };
        set_up(&server);
        if server.write_all(hello).await.is_ok() {
            // An error only means that one side went away.
            let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
        }
        return;
    }
    debug!("could not pass on a connection to {target:?}, host {host:?}");
}
