//! What the tests share: real captures, edits by name, and a proxy between a fake app and a fake YouTube.

pub use std::collections::{BTreeMap, BTreeSet};
pub use std::fs;
pub use std::ops::Range;
pub use std::os::unix::fs::PermissionsExt;
pub use std::path::{Path, PathBuf};
pub use std::process::Command;
pub use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
pub use std::sync::{Arc, Mutex};
pub use std::time::Duration;

pub use bytes::Bytes;
pub use http::{Request, Response};

pub use crate::channel_list::{ChannelList, AISLIST, AI_ARTISTS};
pub use crate::clock::epoch;
pub use crate::compression::{compress_body, decompress_body};
pub use crate::config::Config;
pub use crate::mutator::*;
pub use crate::proto::{contains_bytes, decode_fields, encode_fields, Field};
pub use crate::proxy::testing::*;
pub use crate::proxy::{classify_sni, SniAction};
pub use crate::rules::{Rules, DEFAULT_RULES_JSON};

use crate::daemon::{DaemonState, Host};
use crate::http_client::{
    collect_limited_body, empty_body, full_body, install_crypto_provider, ring_provider, ProxyBody, SharedHttpClient,
};
use crate::x509;
use hyper::body::Incoming;
use hyper_util::rt::{TokioExecutor, TokioIo};
use std::future::Future;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

pub const YOUTUBE: &str = "com.google.android.youtube";

pub const SAMPLE_GUIDE: &str = "samples_watch/01_youtubei_v1_guide.pb";
pub const SAMPLE_GET_WATCH: &str = "samples_watch/03_youtubei_v1_get_watch.pb";
pub const SAMPLE_GET_WATCH_AUDIO: &str = "samples_audio/03_youtubei_v1_get_watch.pb";
pub const SAMPLE_STREAMING_BROWSE: &str = "samples/01_youtubei_v1_streaming_browse.pb";
pub const SAMPLE_STREAMING_BROWSE_AUDIO: &str = "samples_audio/01_youtubei_v1_streaming_browse.pb";

/// The folder with real captured responses. They belong to an account, so they are not in the repository.
pub fn fixture_dir() -> PathBuf {
    let dir =
        std::env::var_os("DEPURATE_FIXTURE_DIR").expect("set DEPURATE_FIXTURE_DIR to the folder with the captures");
    dir.into()
}

pub fn read_fixture(name: &str) -> Vec<u8> {
    let path = fixture_dir().join(name);
    fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A folder that is removed again when the test ends.
pub struct TempDir(PathBuf);

impl std::ops::Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn temp_test_dir(tag: &str) -> TempDir {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let name = format!("depurate_test_{tag}_{}_{}", std::process::id(), COUNT.fetch_add(1, Relaxed));
    let dir = std::env::temp_dir().join(name);
    fs::create_dir_all(&dir).unwrap();
    TempDir(dir)
}

pub fn list_of(kind: &'static crate::channel_list::ListKind, text: &str) -> ChannelList {
    let list = ChannelList::load_from(kind, "/nonexistent".into());
    list.replace(text);
    list
}

pub fn policy(cfg: &Config, rules: &Rules) -> Policy {
    Policy::new(Arc::new(cfg.clone()), Arc::new(rules.clone()))
}

type Edited = (Vec<u8>, MutationOutcome);

pub fn edit_with(
    path: &str,
    buf: &[u8],
    cfg: &Config,
    rules: &Rules,
    enr: &ExternalEnrichment,
    lookups: Lookups,
) -> Edited {
    let (edited, outcome) = mutate_response(path, buf, &policy(cfg, rules), enr, lookups);
    (edited.unwrap_or_else(|| buf.to_vec()), outcome)
}

/// Declares one function for each kind of response, to keep the tests short.
macro_rules! edits {
    ($($name:ident = $path:literal;)*) => {$(
        pub fn $name(buf: &[u8], cfg: &Config, rules: &Rules) -> Edited {
            edit_with($path, buf, cfg, rules, &ExternalEnrichment::default(), Lookups::default())
        }
    )*};
    (enriched $($name:ident = $path:literal;)*) => {$(
        pub fn $name(buf: &[u8], cfg: &Config, rules: &Rules, enr: &ExternalEnrichment) -> Edited {
            edit_with($path, buf, cfg, rules, enr, Lookups::default())
        }
    )*};
}

edits! {
    mutate_guide = "/youtubei/v1/guide";
    mutate_browse = "/youtubei/v1/browse";
    mutate_streaming_browse = "/youtubei/v1/streaming_browse";
    mutate_reel_watch_sequence = "/youtubei/v1/reel/reel_watch_sequence";
    mutate_heartbeat = "/youtubei/v1/player/heartbeat";
    mutate_share_panel = "/youtubei/v1/share/get_share_panel";
}
edits! { enriched
    mutate_get_watch = "/youtubei/v1/get_watch";
    mutate_player_response = "/youtubei/v1/player";
    mutate_watch_next = "/youtubei/v1/next";
    mutate_resolve_url = "/youtubei/v1/navigation/resolve_url";
    mutate_reel_item_watch = "/youtubei/v1/reel/reel_item_watch";
}

pub fn get_watch_meta(buf: &[u8], rules: &Rules) -> VideoMeta {
    describe_response("/youtubei/v1/get_watch", buf, rules).0
}

/// A message whose parts are messages too: `nested(&[4, 1], b"x")` is field 1 inside field 4.
pub fn nested(path: &[u32], value: impl Into<Vec<u8>>) -> Vec<u8> {
    path.iter().rev().fold(value.into(), |inner, &number| encode_fields(&[Field::bytes(number, inner)]))
}

/// Follows field numbers into a message.
pub fn field_at<'a>(message: &'a [u8], path: &[u32]) -> Option<Field<'a>> {
    let (&number, inner) = path.split_first()?;
    let mut found = decode_fields(message).ok()?.into_iter().filter(|field| field.number == number);
    if inner.is_empty() {
        found.next()
    } else {
        found.find_map(|field| field_at(field.as_borrowed_bytes()?, inner))
    }
}

pub fn number_at(message: &[u8], path: &[u32]) -> Option<u64> {
    field_at(message, path)?.as_varint()
}

pub fn text_at<'a>(message: &'a [u8], path: &[u32]) -> Option<&'a str> {
    field_at(message, path)?.as_str()
}

pub fn has(message: &[u8], text: &str) -> bool {
    contains_bytes(message, text.as_bytes())
}

pub fn count(message: &[u8], text: &str) -> usize {
    message.windows(text.len()).filter(|part| *part == text.as_bytes()).count()
}

pub fn has_note(outcome: &MutationOutcome, start: &str) -> bool {
    outcome.notes.iter().any(|note| note.starts_with(start))
}

pub const SECTION_LIST: u32 = 49399797;

/// One card, as every feed holds them.
pub fn card(content: impl Into<Vec<u8>>) -> Vec<u8> {
    nested(&[ELEMENT], content)
}

/// A repeated field.
pub fn repeated(number: u32, items: &[Vec<u8>]) -> Vec<u8> {
    items.iter().flat_map(|item| nested(&[number], item.as_slice())).collect()
}

/// A feed with one section that holds these cards.
pub fn feed(cards: &[Vec<u8>]) -> Vec<u8> {
    nested(&[SECTION_LIST, 1, ITEM_SECTION], repeated(1, cards))
}

/// Settings with every switch in the same position, except the modes that would hide everything else.
pub fn all_switches(on: bool) -> Config {
    let mut cfg = serde_json::to_value(Config::default()).unwrap();
    for section in cfg.as_object_mut().unwrap().values_mut().filter_map(|section| section.as_object_mut()) {
        section.values_mut().filter(|value| value.is_boolean()).for_each(|value| *value = on.into());
    }
    let mut cfg: Config = serde_json::from_value(cfg).unwrap();
    (cfg.feed.focus_mode, cfg.playback.radio_mode) = (false, false);
    cfg
}

/// Every option in use, also those that are not switches.
pub fn everything_on() -> Config {
    let mut cfg = all_switches(true);
    let playback = &mut cfg.playback;
    playback.preferred_caption_lang = "en".into();
    playback.secondary_caption_lang = "ar".into();
    playback.autoplay_mix_limit = 5;
    playback.spoof_app_version = "19.16.39".into();
    (playback.min_video_height, playback.max_video_height, playback.playback_buffer_ms) = (720, 1080, 30_000);
    let feed = &mut cfg.feed;
    (feed.hide_watched_threshold, feed.min_video_duration_min, feed.max_video_duration_min) = (80, 2, 45);
    feed.blocked_keywords = vec!["iphone".into(), "prank".into()];
    feed.custom_filters = vec!["test_custom.eml".into()];
    cfg.integrations.dearrow_thumbnail_mode = "hq2".into();
    cfg.integrations.return_youtube_username = "name_and_handle".into();
    cfg
}

pub const ENDPOINTS: [&str; 12] = [
    "guide",
    "player",
    "player/heartbeat",
    "get_watch",
    "streaming_browse",
    "browse",
    "search",
    "next",
    "navigation/resolve_url",
    "reel/reel_watch_sequence",
    "reel/reel_item_watch",
    "share/get_share_panel",
];

/// Repeatable pseudorandom numbers (xorshift).
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }

    pub fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.next() as u8).collect()
    }
}

pub fn guide_with_shorts() -> Vec<u8> {
    let tab = |id: &str| nested(&[1, 117866661, 1], id);
    nested(&[4, 117866661], [tab("FEwhat_to_watch"), tab("FEshorts")].concat())
}

pub fn run_async<T>(work: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(work)
}

pub fn daemon_state(cfg: Config, http: SharedHttpClient) -> Arc<DaemonState> {
    let host = Host {
        api_level: 34,
        ca_hash: String::new(),
        listen_addr: String::new(),
        has_ipv6: false,
        net_backend: "none",
    };
    Arc::new(DaemonState::new(cfg, Rules::default(), http, host))
}

/// One HTTP/1.1 answer as the app received it, with its head in lowercase.
#[derive(Debug)]
pub struct Reply {
    pub head: String,
    pub body: Vec<u8>,
}

impl Reply {
    fn parse_all(mut raw: &[u8]) -> Vec<Self> {
        let mut replies = Vec::new();
        while let Some(end) = raw.windows(4).position(|part| part == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&raw[..end]).to_ascii_lowercase();
            let len = head.split("content-length: ").nth(1).and_then(|rest| rest.lines().next()?.parse().ok());
            let (body, rest) = raw[end + 4..].split_at(len.unwrap_or(0));
            replies.push(Self { head, body: body.to_vec() });
            raw = rest;
        }
        replies
    }

    pub fn status(&self) -> u16 {
        self.head[9..12].parse().unwrap()
    }
}

/// A certificate that signs itself, and its key, both as PEM.
pub fn self_signed(hosts: &[&str], valid: Range<i64>) -> (String, String) {
    let (key, pkcs8) = x509::new_key().unwrap();
    let subject = x509::name(hosts[0], "Test");
    let extensions = x509::server_extensions(hosts, &key, &key);
    let cert = x509::Request { subject: &subject, key: &key, valid, extensions }.sign(&subject, &key).unwrap();
    (x509::to_pem("CERTIFICATE", &cert), x509::to_pem("PRIVATE KEY", &pkcs8))
}

/// Runs `app` on a connection that goes through the proxy. It gets the connection and the name of the host.
/// `server` stands in for YouTube.
fn with_proxy<T, F: Future<Output = T>>(
    cfg: Config,
    server: impl Fn(Request<Bytes>) -> Response<ProxyBody> + Send + Sync + 'static,
    app: impl FnOnce(DuplexStream, String) -> F,
) -> (T, Arc<DaemonState>) {
    install_crypto_provider();
    run_async(async move {
        let now = epoch().as_secs() as i64;
        let day = 86_400;
        let (cert, key) = self_signed(&["localhost"], now - day..now + day);
        let cert = rustls_pemfile::certs(&mut cert.as_bytes()).next().unwrap().unwrap();
        let key = rustls_pemfile::private_key(&mut key.as_bytes()).unwrap().unwrap();
        let server_tls = rustls::ServerConfig::builder_with_provider(ring_provider());
        let mut server_tls = server_tls
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert.clone()], key)
            .unwrap();
        server_tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server_tls));
        let mut trusted = rustls::RootCertStore::empty();
        trusted.add(cert).unwrap();
        let client_tls = rustls::ClientConfig::builder_with_provider(ring_provider());
        let client_tls = client_tls.with_safe_default_protocol_versions().unwrap();
        let client_tls = client_tls.with_root_certificates(trusted).with_no_client_auth();
        let state = daemon_state(cfg, SharedHttpClient::with_tls_config(client_tls));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = format!("localhost:{}", listener.local_addr().unwrap().port());
        let server = Arc::new(server);
        let upstream = tokio::spawn(async move {
            loop {
                let (socket, _) = listener.accept().await.unwrap();
                let stream = acceptor.accept(socket).await.unwrap();
                let server = Arc::clone(&server);
                let service = hyper::service::service_fn(move |request: Request<Incoming>| {
                    let server = Arc::clone(&server);
                    async move {
                        let (parts, body) = request.into_parts();
                        let body = collect_limited_body(body, 1 << 20).await?;
                        Ok::<_, String>(server(Request::from_parts(parts, body)))
                    }
                });
                tokio::spawn(async move {
                    let server = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new());
                    let _ = server.serve_connection(TokioIo::new(stream), service).await;
                });
            }
        });

        let (app_side, proxy_side) = tokio::io::duplex(1 << 20);
        let proxy = tokio::spawn(serve_http(proxy_side, host.clone(), Arc::clone(&state)));
        let result = app(app_side, host).await;
        proxy.await.unwrap();
        upstream.abort();
        (result, state)
    })
}

/// Sends the requests that `write` makes for a host through the proxy, over one connection, and returns
/// the answers.
pub fn through_proxy(
    cfg: Config,
    write: impl FnOnce(&str) -> Vec<u8>,
    server: impl Fn(Request<Bytes>) -> Response<Bytes> + Send + Sync + 'static,
) -> (Vec<Reply>, Arc<DaemonState>) {
    let server = move |request| server(request).map(full_body);
    with_proxy(cfg, server, |mut app, host| async move {
        app.write_all(&write(&host)).await.unwrap();
        let mut raw = Vec::new();
        app.read_to_end(&mut raw).await.unwrap();
        Reply::parse_all(&raw)
    })
}

/// Asks for one page over HTTP/2, like the app, and gives the answer to `read` while it is still arriving.
/// The server's answer is what comes out of `body`.
pub fn while_arriving<T, F: Future<Output = T>>(
    cfg: Config,
    path: &str,
    head: &'static [(&'static str, &'static str)],
    body: ProxyBody,
    read: impl FnOnce(Response<Incoming>) -> F,
) -> (T, Arc<DaemonState>) {
    let body = Mutex::new(Some(body));
    let server = move |_| {
        let mut answer = Response::new(body.lock().unwrap().take().expect("one request"));
        let fixed = [("content-type", "application/x-protobuf")];
        for &(name, value) in fixed.iter().chain(head) {
            answer.headers_mut().insert(name, value.parse().unwrap());
        }
        answer
    };
    with_proxy(cfg, server, |app, host| async move {
        let connection = hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(app)).await;
        let (mut app, connection) = connection.unwrap();
        let connection = tokio::spawn(connection);
        let request = Request::post(format!("https://{host}{path}")).header("content-type", "application/x-protobuf");
        let answer = app.send_request(request.body(empty_body()).unwrap());
        let answer = tokio::time::timeout(Duration::from_secs(2), answer).await.expect("the answer is held back");
        let result = read(answer.unwrap()).await;
        drop(app);
        let _ = connection.await;
        result
    })
}

/// An HTTP/1.1 request as an app would send it. `headers` holds further complete lines.
pub fn http_request(host: &str, method_and_path: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let head = format!(
        "{method_and_path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/x-protobuf\r\nContent-Length: {}\r\n{headers}\r\n",
        body.len()
    );
    [head.as_bytes(), body].concat()
}

pub const LAST: &str = "Connection: close\r\n";

/// A server for requests that must never leave the proxy.
pub fn no_server(request: Request<Bytes>) -> Response<Bytes> {
    panic!("{} reached the server", request.uri())
}
