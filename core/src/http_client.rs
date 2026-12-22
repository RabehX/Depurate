//! HTTPS connections to other servers, for the proxy and for the daemon's own downloads.

use std::error::Error;
use std::fs::{self, File};
use std::future::Future;
use std::io::{self, BufReader, ErrorKind};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http::request::Builder;
use http::{header, HeaderMap, Request, Response, Uri};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Empty, Full, Limited};
use hyper::body::Incoming;
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::connect::dns::{GaiResolver, Name};
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use tower_service::Service;

use crate::ca::{APEX_CACERTS_DIR, SYSTEM_CACERTS_DIR};
use crate::compression::decompress_body;

/// Enough for every answer except the community lists.
pub const MAX_ANSWER_BYTES: usize = 2 * 1024 * 1024;
const USER_AGENT: &str = concat!("Depurate/", env!("CARGO_PKG_VERSION"));

pub type BoxError = Box<dyn Error + Send + Sync>;
pub type ProxyBody = BoxBody<Bytes, BoxError>;
type HttpsClient<R> = Client<HttpsConnector<HttpConnector<R>>, ProxyBody>;

pub fn full_body(bytes: impl Into<Bytes>) -> ProxyBody {
    Full::new(bytes.into()).map_err(|never| match never {}).boxed()
}

/// A body that is passed on as it arrives.
pub fn passing_body(body: Incoming) -> ProxyBody {
    body.map_err(Into::into).boxed()
}

pub fn empty_body() -> ProxyBody {
    Empty::new().map_err(|never| match never {}).boxed()
}

/// `ring` has no post-quantum key exchange, but it is small and builds for every Android target.
#[allow(deprecated)]
fn crypto() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

pub fn ring_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(crypto())
}

pub fn install_crypto_provider() {
    // Fails only when it is already installed.
    let _ = crypto().install_default();
}

/// Android's certificate authorities, or the computer's when running tests there.
fn load_system_root_certs() -> rustls::RootCertStore {
    let mut roots = rustls::RootCertStore::empty();
    let android = [APEX_CACERTS_DIR, SYSTEM_CACERTS_DIR].map(|dir| {
        let files = fs::read_dir(dir).into_iter().flatten().flatten();
        files.map(|file| file.path()).collect::<Vec<_>>()
    });
    let computer = ["/etc/ssl/certs/ca-certificates.crt", "/etc/pki/tls/certs/ca-bundle.crt", "/etc/ssl/cert.pem"];
    for files in android.into_iter().chain(computer.map(|file| vec![PathBuf::from(file)])) {
        for file in files {
            roots.add_parsable_certificates(read_certificates(&file));
        }
        if !roots.is_empty() {
            break;
        }
    }
    roots
}

fn read_certificates(path: &Path) -> Vec<rustls::pki_types::CertificateDer<'static>> {
    let Ok(file) = File::open(path) else { return Vec::new() };
    rustls_pemfile::certs(&mut BufReader::new(file)).filter_map(Result::ok).collect()
}

/// Checks an address that came from a setting or a redirect.
pub fn validate_remote_https_url(url: &str) -> Result<Uri, String> {
    const LOCAL_SUFFIXES: [&str; 5] = [".localhost", ".local", ".internal", ".lan", ".home.arpa"];
    let uri: Uri = url.trim().parse().map_err(|e| format!("invalid URL: {e}"))?;
    if uri.scheme_str() != Some("https") {
        return Err("only https:// URLs are allowed".into());
    }
    let host = uri.host().unwrap_or_default().trim_matches(['[', ']']).to_ascii_lowercase();
    if host.is_empty() {
        return Err("URL missing host".into());
    }
    if host == "localhost" || LOCAL_SUFFIXES.iter().any(|suffix| host.ends_with(suffix)) {
        return Err(format!("blocked local/private host: {host}"));
    }
    match host.parse() {
        Ok(ip) if is_blocked_ip(ip) => Err(format!("blocked private/loopback IP: {ip}")),
        _ => Ok(uri),
    }
}

/// Addresses inside the device or the home network. Nothing from outside may lead there.
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let is_carrier_nat = ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64;
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.is_multicast()
                || ip.is_documentation()
                || is_carrier_nat
        }
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
        }
    }
}

/// Looks up hosts and refuses local addresses. The connection uses exactly the addresses checked here,
/// so a second lookup cannot return something else.
#[derive(Clone, Default)]
pub struct SafePublicResolver;

impl SafePublicResolver {
    pub async fn resolve_host(host: &str) -> io::Result<Vec<SocketAddr>> {
        let host = host.trim().trim_matches(['[', ']']);
        let addrs: Vec<SocketAddr> = match host.parse() {
            _ if host.is_empty() => return Err(io::Error::new(ErrorKind::InvalidInput, "DNS lookup missing host")),
            Ok(ip) => vec![SocketAddr::new(ip, 0)],
            Err(_) => {
                let lookup = tokio::net::lookup_host((host, 0));
                tokio::time::timeout(Duration::from_secs(5), lookup).await??.collect()
            }
        };
        if let Some(addr) = addrs.iter().find(|addr| is_blocked_ip(addr.ip())) {
            let message = format!("blocked private/loopback IP: {}", addr.ip());
            return Err(io::Error::new(ErrorKind::PermissionDenied, message));
        }
        if addrs.is_empty() {
            return Err(io::Error::new(ErrorKind::NotFound, "DNS lookup returned no addresses"));
        }
        Ok(addrs)
    }
}

impl Service<Name> for SafePublicResolver {
    type Response = std::vec::IntoIter<SocketAddr>;
    type Error = io::Error;
    type Future = Pin<Box<dyn Future<Output = io::Result<Self::Response>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, name: Name) -> Self::Future {
        Box::pin(async move { Ok(Self::resolve_host(name.as_str()).await?.into_iter()) })
    }
}

#[derive(Clone)]
pub struct SharedHttpClient {
    /// For requests the apps make. Their hosts come from the fixed list in the rules.
    apps: HttpsClient<GaiResolver>,
    /// For the daemon's own requests, whose addresses the user can change.
    own: HttpsClient<SafePublicResolver>,
}

impl SharedHttpClient {
    pub fn new() -> Self {
        let tls = rustls::ClientConfig::builder_with_provider(ring_provider())
            .with_safe_default_protocol_versions()
            .expect("ring supports the default TLS versions");
        Self::with_tls_config(tls.with_root_certificates(load_system_root_certs()).with_no_client_auth())
    }

    pub fn with_tls_config(tls: rustls::ClientConfig) -> Self {
        Self { apps: https_client(GaiResolver::new(), tls.clone()), own: https_client(SafePublicResolver, tls) }
    }

    /// Passes on a request from an app.
    pub async fn request(&self, request: Request<ProxyBody>) -> Result<Response<Incoming>, String> {
        self.apps.request(request).await.map_err(|e| describe(&e))
    }

    /// Downloads a file. `timeout` applies to each step, not to the whole download.
    pub async fn download(&self, url: &str, timeout: Duration, max_bytes: usize) -> Result<Bytes, String> {
        match self.get_limited(url, timeout, max_bytes).await? {
            (200, body) => Ok(body),
            (status, _) => Err(format!("HTTP status {status}")),
        }
    }

    /// Fetches an answer from a web service, with its HTTP status.
    pub async fn get(&self, url: &str, timeout: Duration) -> Result<(u16, Bytes), String> {
        self.get_limited(url, timeout, MAX_ANSWER_BYTES).await
    }

    async fn get_limited(&self, url: &str, timeout: Duration, max_bytes: usize) -> Result<(u16, Bytes), String> {
        let mut url = url.to_owned();
        for _ in 0..4 {
            let uri = validate_remote_https_url(&url)?;
            let (status, headers, body) = self.send(Request::get(&uri), empty_body(), timeout, max_bytes).await?;
            let target = headers.get(header::LOCATION).and_then(|target| target.to_str().ok());
            url = match target.filter(|_| matches!(status, 301 | 302 | 307 | 308)) {
                None => return Ok((status, body)),
                Some(target) if target.starts_with('/') => {
                    format!("https://{}{target}", uri.authority().map_or("", |authority| authority.as_str()))
                }
                Some(target) => target.to_owned(),
            };
        }
        Err("too many redirects".into())
    }

    pub async fn post(
        &self,
        url: &str,
        content_type: &str,
        authorization: Option<&str>,
        body: String,
        timeout: Duration,
    ) -> Result<(u16, Bytes), String> {
        let mut request = Request::post(validate_remote_https_url(url)?).header(header::CONTENT_TYPE, content_type);
        if let Some(authorization) = authorization {
            request = request.header(header::AUTHORIZATION, authorization);
        }
        let (status, _, body) = self.send(request, full_body(body), timeout, MAX_ANSWER_BYTES).await?;
        Ok((status, body))
    }

    async fn send(
        &self,
        request: Builder,
        body: ProxyBody,
        timeout: Duration,
        max_bytes: usize,
    ) -> Result<(u16, HeaderMap, Bytes), String> {
        let request = request.header(header::USER_AGENT, USER_AGENT).header(header::ACCEPT_ENCODING, "gzip");
        let request = request.body(body).map_err(|e| format!("build request: {e}"))?;
        let response = tokio::time::timeout(timeout, self.own.request(request)).await;
        let (parts, body) = response.map_err(|_| "no answer in time")?.map_err(|e| describe(&e))?.into_parts();
        let body = tokio::time::timeout(timeout, collect_limited_body(body, max_bytes)).await;
        let packed = body.map_err(|_| "the answer took too long")??;
        let encoding = parts.headers.get(header::CONTENT_ENCODING).and_then(|name| name.to_str().ok());
        let body = decompress_body(encoding.unwrap_or_default(), &packed)?;
        Ok((parts.status.as_u16(), parts.headers, body))
    }
}

fn https_client<R>(resolver: R, tls: rustls::ClientConfig) -> HttpsClient<R>
where
    R: Service<Name, Error: Into<Box<dyn Error + Send + Sync>>, Future: Send> + Clone + Send + Sync + 'static,
    R::Response: Iterator<Item = SocketAddr>,
    HttpsConnector<HttpConnector<R>>: Clone + Send + Sync + 'static,
{
    let mut tcp = HttpConnector::new_with_resolver(resolver);
    tcp.enforce_http(false);
    tcp.set_nodelay(true);
    tcp.set_connect_timeout(Some(Duration::from_secs(10)));
    let https = HttpsConnectorBuilder::new().with_tls_config(tls).https_only().enable_all_versions();
    Client::builder(TokioExecutor::new())
        .pool_idle_timeout(Duration::from_secs(30))
        .pool_max_idle_per_host(4)
        .build(https.wrap_connector(tcp))
}

/// An error together with everything that caused it.
fn describe(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(error) = cause {
        text = format!("{text}: {error}");
        cause = error.source();
    }
    text
}

pub async fn collect_limited_body<B>(body: B, max_bytes: usize) -> Result<Bytes, String>
where
    B: hyper::body::Body<Data = Bytes> + Unpin,
    B::Error: Into<Box<dyn Error + Send + Sync>>,
{
    let body = Limited::new(body, max_bytes).collect().await;
    Ok(body.map_err(|e| format!("read body: {e}"))?.to_bytes())
}

pub fn percent_encode(text: &str) -> String {
    let encode = |b: u8| match b {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => char::from(b).to_string(),
        _ => format!("%{b:02X}"),
    };
    text.bytes().map(encode).collect()
}
