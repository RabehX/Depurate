//! Removes tracking from links in text and in messages.

use crate::mutator::{Ctx, MutationOutcome};
use crate::proto::{walk_bytes, Edit};

pub(super) fn mutate_share_panel(buf: &[u8], ctx: &Ctx, o: &mut MutationOutcome) -> Option<Vec<u8>> {
    let cleaned = clean_message_links(buf, ctx)?;
    o.note("privacy:sanitized_links");
    Some(cleaned)
}

pub(super) fn clean_message_links(buf: &[u8], ctx: &Ctx) -> Option<Vec<u8>> {
    let (bypass, strip_si) = (ctx.cfg.privacy.bypass_link_redirects, ctx.cfg.privacy.sanitize_share_links);
    if !bypass && !strip_si {
        return None;
    }
    let edit = &mut |_, val: &[u8]| match std::str::from_utf8(val) {
        Ok(url) if is_web_url(url) => {
            let cleaned = clean_url(url, bypass, strip_si);
            (cleaned != url).then(|| cleaned.into_bytes()).into()
        }
        _ => Edit::Descend,
    };
    walk_bytes(buf, 40, &[b"youtube.com/redirect", b"?si=", b"&si="], edit).map(|(out, _)| out)
}

fn is_web_url(s: &str) -> bool {
    s.starts_with("http://") || s.starts_with("https://")
}

/// Cleans every link inside a longer text.
pub fn clean_text_links(text: &str, bypass: bool, strip_si: bool) -> String {
    let ends_link = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']');
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(start) = [rest.find("http://"), rest.find("https://")].into_iter().flatten().min() {
        let (before, link) = rest.split_at(start);
        let (link, after) = link.split_at(link.find(ends_link).unwrap_or(link.len()));
        out.push_str(before);
        out.push_str(&clean_url(link, bypass, strip_si));
        rest = after;
    }
    out + rest
}

/// Unwraps `youtube.com/redirect?q=…` and removes share tracking.
pub fn clean_url(url: &str, bypass: bool, strip_si: bool) -> String {
    let target = bypass.then(|| redirect_target(url)).flatten();
    let url = target.as_deref().unwrap_or(url);
    let Some((base, query)) =
        url.split_once('?').filter(|_| strip_si && (url.contains("?si=") || url.contains("&si=")))
    else {
        return url.to_owned();
    };
    let (query, fragment) = query.split_once('#').map_or((query, None), |(q, f)| (q, Some(f)));
    let is_tracking = |p: &&str| p.is_empty() || p.starts_with("si=") || p.starts_with("feature=share");
    let kept: Vec<&str> = query.split('&').filter(|p| !is_tracking(p)).collect();
    let mut cleaned = base.to_owned();
    if !kept.is_empty() {
        cleaned = cleaned + "?" + &kept.join("&");
    }
    if let Some(fragment) = fragment {
        cleaned = cleaned + "#" + fragment;
    }
    cleaned
}

fn redirect_target(url: &str) -> Option<String> {
    let (_, query) = url.split_once('?').filter(|_| url.contains("youtube.com/redirect"))?;
    query.split('&').filter_map(|p| p.strip_prefix("q=")).map(percent_decode).find(|target| is_web_url(target))
}

fn percent_decode(input: &str) -> String {
    let mut out = Vec::with_capacity(input.len());
    let mut bytes = input.as_bytes();
    while let [first, rest @ ..] = bytes {
        bytes = rest;
        let hex = rest.get(..2).filter(|hex| *first == b'%' && hex.iter().all(u8::is_ascii_hexdigit));
        match hex.and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                bytes = &rest[2..];
            }
            None => out.push(if *first == b'+' { b' ' } else { *first }),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
