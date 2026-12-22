//! Answers the HTTP requests of the apps: blocks some, edits some, and passes the rest on.

use std::convert::Infallible;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::header::{HeaderValue, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE};
use http::request::Parts;
use http::{Request, Response, StatusCode, Uri};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::time::timeout;

use super::headers::{self, verify_host_matches_sni};
use super::isolated;
use super::responses::edit_response;
use super::watch::{edit_while_arriving, GET_WATCH};
use crate::clock::epoch_ms;
use crate::compression::{compress_body, decompress_body, Unpacker};
use crate::daemon::DaemonState;
use crate::http_client::{collect_limited_body, empty_body, full_body, passing_body, ProxyBody};
use crate::mutator::{
    can_mutate_response, choose_formats, mutate_outgoing_request, needs_outgoing_request_mutation,
    stream_chosen_by_server, Policy, STREAM,
};

const MAX_REQUEST_BYTES: usize = 512 * 1024;
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// Pages that depend on the settings even when nothing in them was changed this time.
const PAGES: [&str; 4] =
    ["/youtubei/v1/streaming_browse", "/youtubei/v1/browse", "/youtubei/v1/next", "/youtubei/v1/guide"];
const POST_HISTORY: [&str; 3] = ["/api/stats/atr", "/youtubei/v1/log_event", "/youtubei/v1/backstage/impression"];

/// Serves one connection until the app closes it.
pub async fn serve_http<IO>(io: IO, host: String, state: Arc<DaemonState>)
where
    IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let host: Arc<str> = host.into();
    let service = service_fn(move |request| {
        let (host, state) = (Arc::clone(&host), Arc::clone(&state));
        async move { Ok::<_, Infallible>(answer(request, &host, &state).await.unwrap_or_else(empty_response)) }
    });
    let mut server = auto::Builder::new(TokioExecutor::new());
    server.http1().timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(10));
    server
        .http2()
        .timer(TokioTimer::new())
        .max_concurrent_streams(128)
        .keep_alive_interval(Some(Duration::from_secs(20)))
        .keep_alive_timeout(Duration::from_secs(10))
        .initial_stream_window_size(4 * 1024 * 1024)
        .initial_connection_window_size(8 * 1024 * 1024);
    // An error here only means that the app went away.
    let _ = server.serve_connection(TokioIo::new(io), service).await;
}

/// The answer to one request, or the status to refuse it with.
async fn answer(
    request: Request<Incoming>,
    host: &str,
    state: &Arc<DaemonState>,
) -> Result<Response<ProxyBody>, StatusCode> {
    if !verify_host_matches_sni(request.uri(), request.headers(), host) {
        return Err(StatusCode::MISDIRECTED_REQUEST);
    }
    state.stats.requests_total.fetch_add(1, Relaxed);
    let path = request.uri().path().to_owned();
    let policy = state.active_policy();
    if let Some(block) = policy.as_deref().and_then(|policy| Block::find(&path, policy)) {
        debug!("block {host}{path} -> {} ({})", block.status, block.reason);
        state.stats.requests_mutated.fetch_add(1, Relaxed);
        state.stats.ads_blocked.fetch_add(block.is_ad.into(), Relaxed);
        return Ok(block.response());
    }

    debug!("send {host}{path}");
    let response_policy = policy.as_ref().filter(|_| can_mutate_response(&path));
    let request_policy = policy.as_ref().filter(|policy| needs_outgoing_request_mutation(&path, &policy.cfg));
    let (mut parts, body) = request.into_parts();
    if response_policy.is_some() {
        headers::ask_for_readable_answer(&mut parts.headers);
    }
    let body = match request_policy {
        Some(policy) => edited_request(&mut parts, body, policy, state).await?,
        None => passing_body(body),
    };
    let mut upstream = send(parts, host, body, state).await?;

    headers::clean_response(upstream.headers_mut());
    match response_policy {
        Some(policy) if upstream.status() == StatusCode::OK && headers::is_protobuf(upstream.headers()) => {
            edited_response(&path, upstream, policy, state).await
        }
        _ => Ok(upstream.map(passing_body)),
    }
}

/// A request that is answered here instead of being sent.
struct Block {
    status: StatusCode,
    reason: &'static str,
    is_ad: bool,
}

impl Block {
    fn find(path: &str, policy: &Policy) -> Option<Self> {
        let (cfg, rules) = (&policy.cfg, &policy.rules);
        let block_ads = cfg.playback.block_ads;
        let has_prefix = |prefixes: &[&str]| prefixes.iter().any(|prefix| path.starts_with(prefix));
        let (status, reason, is_ad) = if block_ads && rules.should_block_ad_path(path) {
            (StatusCode::OK, "ad request", true)
        } else if cfg.feed.disable_tv_signin_popup && path == "/youtubei/v1/mdx/handoff" {
            (StatusCode::OK, "TV sign-in", false)
        } else if block_ads && has_prefix(&["/pagead/"]) {
            (StatusCode::NO_CONTENT, "ad request", true)
        } else if cfg.privacy.ghost_mode && rules.should_drop_ghost_path(path) {
            (StatusCode::NO_CONTENT, "ghost mode", false)
        } else if cfg.privacy.disable_post_history && has_prefix(&POST_HISTORY) {
            (StatusCode::NO_CONTENT, "post history", false)
        } else if policy.strip_onesie && path == "/initplayback" {
            (StatusCode::FORBIDDEN, "onesie", false)
        } else {
            return None;
        };
        Some(Self { status, reason, is_ad })
    }

    fn response(&self) -> Response<ProxyBody> {
        let mut response = empty_response(self.status);
        if self.status == StatusCode::OK {
            response.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/x-protobuf"));
        }
        response
    }
}

async fn edited_request(
    parts: &mut Parts,
    body: Incoming,
    policy: &Arc<Policy>,
    state: &DaemonState,
) -> Result<ProxyBody, StatusCode> {
    let (path, headers) = (parts.uri.path().to_owned(), &mut parts.headers);
    let is_stream = path == STREAM;
    let stream = parts.uri.query().filter(|_| is_stream).and_then(stream_chosen_by_server);
    if is_stream && stream.is_none() {
        return Ok(passing_body(body));
    }
    let body = timeout(Duration::from_secs(10), collect_limited_body(body, MAX_REQUEST_BYTES)).await;
    let Ok(Ok(original)) = body else { return Err(StatusCode::BAD_REQUEST) };
    if original.is_empty() || !headers::is_protobuf(headers) {
        return Ok(full_body(original));
    }
    let is_cold_start = path.ends_with("browse") && state.session.is_app_start(epoch_ms());
    let (encoding, packed) = (headers::text(headers, CONTENT_ENCODING), original.clone());
    let policy = Arc::clone(policy);
    let wanted = stream.and_then(|stream| state.wanted_formats.get(stream)).unwrap_or_default();
    let edited = isolated("editing a request", move || {
        let request = decompress_body(&encoding, &packed).ok()?;
        let edited = match is_stream {
            true => choose_formats(&request, &policy.cfg.playback, &wanted),
            false => mutate_outgoing_request(&path, &request, &policy.cfg, is_cold_start),
        }?;
        compress_body(&encoding, edited).ok()
    });
    let body = match edited.await.flatten() {
        Some(edited) => {
            state.stats.requests_mutated.fetch_add(1, Relaxed);
            Bytes::from(edited)
        }
        None => original,
    };
    // Servers reject an HTTP/2 request whose size is not the declared one.
    headers.insert(CONTENT_LENGTH, body.len().into());
    Ok(full_body(body))
}

/// Passes a request on to the server that the app wanted.
async fn send(
    mut parts: Parts,
    host: &str,
    body: ProxyBody,
    state: &DaemonState,
) -> Result<Response<Incoming>, StatusCode> {
    let target = parts.uri.path_and_query().map_or("/", |target| target.as_str());
    let uri = Some(target).filter(|target| target.starts_with('/') && !target.starts_with("//"));
    let uri = uri.and_then(|target| format!("https://{host}{target}").parse::<Uri>().ok());
    headers::clean_request(&mut parts.headers);
    let mut request = Request::new(body);
    *request.method_mut() = parts.method;
    *request.uri_mut() = uri.ok_or(StatusCode::BAD_GATEWAY)?;
    *request.headers_mut() = parts.headers;
    let path = request.uri().path().to_owned();
    match timeout(Duration::from_secs(20), state.http.request(request)).await {
        Ok(Ok(response)) => Ok(response),
        Ok(Err(e)) => {
            warn_rarely!("{host}{path}: {e}");
            Err(StatusCode::BAD_GATEWAY)
        }
        Err(_) => {
            warn_rarely!("{host}{path}: no answer from the server");
            Err(StatusCode::GATEWAY_TIMEOUT)
        }
    }
}

async fn edited_response(
    path: &str,
    upstream: Response<Incoming>,
    policy: &Arc<Policy>,
    state: &Arc<DaemonState>,
) -> Result<Response<ProxyBody>, StatusCode> {
    let (mut parts, body) = upstream.into_parts();
    let encoding = headers::text(&parts.headers, CONTENT_ENCODING);
    if let Some(unpacker) = Unpacker::new(&encoding).filter(|_| path == GET_WATCH) {
        headers::forbid_caching(&mut parts.headers);
        // The size is known only at the end.
        parts.headers.remove(CONTENT_LENGTH);
        parts.headers.remove(CONTENT_ENCODING);
        return Ok(Response::from_parts(parts, edit_while_arriving(body, unpacker, policy, state)));
    }
    let body = timeout(Duration::from_secs(25), collect_limited_body(body, MAX_RESPONSE_BYTES)).await;
    let Ok(Ok(original)) = body else { return Err(StatusCode::BAD_GATEWAY) };
    let edited = edit_response(path, &encoding, original.clone(), policy, state).await;
    if edited.is_some() || PAGES.contains(&path) {
        headers::forbid_caching(&mut parts.headers);
    }
    let body = match edited {
        Some(edited) => {
            state.stats.requests_mutated.fetch_add(1, Relaxed);
            // Between two programs on the same device, packing it again would only cost time.
            parts.headers.remove(CONTENT_ENCODING);
            Bytes::from(edited)
        }
        None => original,
    };
    parts.headers.insert(CONTENT_LENGTH, body.len().into());
    Ok(Response::from_parts(parts, full_body(body)))
}

fn empty_response(status: StatusCode) -> Response<ProxyBody> {
    let mut response = Response::new(empty_body());
    *response.status_mut() = status;
    if status != StatusCode::NO_CONTENT {
        response.headers_mut().insert(CONTENT_LENGTH, HeaderValue::from_static("0"));
    }
    response
}
