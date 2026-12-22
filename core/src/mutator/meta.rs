//! Reads what a response is about: which video, whose, how long, from which playlist.

use crate::mutator::ids::{HEADLINE, PLAYLIST_PANEL, WATCH_COLUMN, WATCH_ENDPOINT};
use crate::proto::{fields, find_map_at};
use crate::rules::Rules;

#[derive(Debug, Default, Clone)]
pub struct VideoMeta {
    pub video_id: Option<String>,
    pub channel_id: Option<String>,
    pub duration_ms: Option<u64>,
    pub is_live: bool,
    pub title: Option<String>,
    pub author: Option<String>,
}

/// The video and playlist a watch response belongs to.
pub fn describe_response(path: &str, buf: &[u8], rules: &Rules) -> (VideoMeta, Option<String>) {
    match path {
        "/youtubei/v1/get_watch" => (from_get_watch(buf, rules), find_map_at(buf, &[1, 3], &playlist_id)),
        "/youtubei/v1/player" => (from_player(buf, rules), None),
        "/youtubei/v1/next" => {
            let video_id = find_map_at(buf, &[9, WATCH_ENDPOINT], &endpoint_video_id).map(str::to_owned);
            (VideoMeta { video_id, ..Default::default() }, playlist_id(buf))
        }
        _ => Default::default(),
    }
}

pub(super) fn from_get_watch(buf: &[u8], rules: &Rules) -> VideoMeta {
    let known = |player| Some(from_player(player, rules)).filter(|meta| meta.video_id.is_some());
    let mut meta = find_map_at(buf, &[1, 2], &known).unwrap_or_default();
    // The page around the player may show a translated title.
    let headline = |page| find_map_at(page, &HEADLINE, &|text| std::str::from_utf8(text).ok());
    if let Some(title) = find_map_at(buf, &[1, 3], &headline).filter(|title| !title.is_empty()) {
        meta.title = Some(title.to_owned());
    }
    meta
}

pub(super) fn from_player(buf: &[u8], rules: &Rules) -> VideoMeta {
    find_map_at(buf, &[rules.player.video_details_field], &|details| Some(video_details(details))).unwrap_or_default()
}

fn video_details(buf: &[u8]) -> VideoMeta {
    let mut meta = VideoMeta::default();
    for f in fields(buf) {
        let text = f.as_str().filter(|s| !s.is_empty());
        let channel = text.filter(|s| s.starts_with("UC") && s.len() >= 16);
        let owned = |s: Option<&str>| s.map(str::to_owned);
        match f.number {
            1 if text.is_some_and(|s| s.len() == 11) => meta.video_id = owned(text),
            15 if text.is_some() => meta.title = owned(text),
            // The length moved between a number and a string; some versions put the channel here.
            16 => match f.as_varint().or_else(|| text?.trim().parse().ok()) {
                Some(0) => meta.is_live = true,
                Some(secs) => meta.duration_ms = Some(secs.saturating_mul(1000)),
                None if channel.is_some() => meta.channel_id = owned(channel),
                None => {}
            },
            19 if channel.is_some() => meta.channel_id = owned(channel),
            33 if text.is_some() => meta.author = owned(text),
            35 if f.as_varint() == Some(1) => meta.is_live = true,
            _ => {}
        }
    }
    meta
}

/// Endless mixes are playlists whose names start with these letters. Those YouTube Music puts together by hand do end.
pub fn is_mix(playlist: &str) -> bool {
    playlist.starts_with("RD") && !playlist.starts_with("RDCLAK")
}

fn playlist_id(watch_next: &[u8]) -> Option<String> {
    find_map_at(watch_next, &[7, WATCH_COLUMN, 2, PLAYLIST_PANEL, 5], &|id| {
        std::str::from_utf8(id).ok().filter(|s| !s.is_empty()).map(str::to_owned)
    })
}

/// The video ID in field 1 of a watch endpoint.
pub(super) fn endpoint_video_id(endpoint: &[u8]) -> Option<&str> {
    fields(endpoint).filter(|f| f.number == 1).filter_map(|f| f.as_str()).find(|id| is_video_id(id))
}

pub(super) fn is_video_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}
