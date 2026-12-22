//! Keeps the headers right when a message is passed on or edited.

use http::header::{self, HeaderMap, HeaderName, HeaderValue};
use http::Uri;

/// These describe a single connection, so they are never passed on to the next one.
const HOP_BY_HOP: [&str; 6] = ["connection", "keep-alive", "proxy-connection", "transfer-encoding", "upgrade", "te"];
/// Compression dictionaries and cache checks make sense only for the original answer, not an edited one.
const PARTIAL_ANSWERS: [&str; 5] =
    ["available-dictionary", "sec-available-dictionary", "dictionary-id", "if-none-match", "if-modified-since"];
/// A dictionary would be used for later answers, and `alt-svc` would move the app to QUIC, past the proxy.
const FUTURE_ANSWERS: [&str; 3] = ["use-as-dictionary", "available-dictionary", "alt-svc"];
const CACHING: [&str; 5] = ["etag", "last-modified", "expires", "cache-control", "pragma"];

fn remove(headers: &mut HeaderMap, names: &[&str]) {
    for name in names {
        headers.remove(*name);
    }
}

pub fn clean_request(headers: &mut HeaderMap) {
    remove(headers, &HOP_BY_HOP);
    // The address already names the host.
    headers.remove(header::HOST);
}

/// Asks for a full answer in a form that can be read here.
pub fn ask_for_readable_answer(headers: &mut HeaderMap) {
    remove(headers, &PARTIAL_ANSWERS);
    headers.insert(header::ACCEPT_ENCODING, HeaderValue::from_static("gzip"));
}

pub fn clean_response(headers: &mut HeaderMap) {
    remove(headers, &HOP_BY_HOP);
    remove(headers, &FUTURE_ANSWERS);
}

/// Keeps the app from storing an answer that depends on the current settings.
pub fn forbid_caching(headers: &mut HeaderMap) {
    remove(headers, &CACHING);
    let never = HeaderValue::from_static("no-store, no-cache, must-revalidate");
    headers.insert(header::CACHE_CONTROL, never);
}

/// A header in lowercase, or an empty text.
pub fn text(headers: &HeaderMap, name: HeaderName) -> String {
    headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or_default().to_ascii_lowercase()
}

pub fn is_protobuf(headers: &HeaderMap) -> bool {
    let kind = text(headers, header::CONTENT_TYPE);
    let has = |part| kind.contains(part);
    (kind.is_empty() || has("protobuf") || has("octet-stream")) && !has("json") && !has("html") && !has("text/")
}

/// Whether a request asks for the host its connection was opened for. Anything else could be used to
/// reach other servers through the proxy.
pub fn verify_host_matches_sni(uri: &Uri, headers: &HeaderMap, sni: &str) -> bool {
    let expected = without_port(sni);
    let matches = |host: &str| !host.contains('@') && without_port(host).eq_ignore_ascii_case(expected);
    let mut hosts = headers.get_all(header::HOST).iter();
    let host = hosts.next();
    !expected.is_empty()
        && !expected.contains('@')
        && uri.authority().is_none_or(|authority| matches(authority.as_str()))
        && host.is_none_or(|host| host.to_str().is_ok_and(matches))
        && hosts.next().is_none()
}

fn without_port(host: &str) -> &str {
    let host = host.trim();
    if let Some(address) = host.strip_prefix('[') {
        return address.split(']').next().unwrap_or(address);
    }
    match host.rsplit_once(':') {
        // More than one colon is an IPv6 address.
        Some((name, _port)) if !name.contains(':') => name,
        _ => host,
    }
}
