//! Community and scrobbling services the user can turn on.

use std::fmt;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use crate::cache::Cache;
use crate::clock::epoch;
use crate::config::IntegrationsConfig;
use crate::http_client::{percent_encode, SharedHttpClient};
use crate::md5::md5_hex;

const CACHED_VIDEOS: usize = 256;
const HALF_HOUR: Duration = Duration::from_secs(1800);
const HIGHLIGHT: &str = "poi_highlight";

/// A part of a video to skip. A highlight has no length: it is the place to jump to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkipSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub category: String,
}

impl SkipSegment {
    pub fn is_highlight(&self) -> bool {
        self.category == HIGHLIGHT
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct RydVotes {
    pub likes: Option<u64>,
    pub dislikes: Option<u64>,
}

/// A song the user listened to.
#[derive(Clone, PartialEq, Eq)]
pub struct Listen {
    pub artist: String,
    pub title: String,
    pub duration_ms: u64,
}

/// For the debug log, which people share. So it does not say which song it was.
impl fmt::Debug for Listen {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "a song of {} s", self.duration_ms / 1000)
    }
}

pub struct IntegrationsClient {
    http: SharedHttpClient,
    segments: Cache<Vec<SkipSegment>>,
    votes: Cache<Option<RydVotes>>,
    titles: Cache<Option<String>>,
}

impl IntegrationsClient {
    pub fn new(http: SharedHttpClient) -> Self {
        Self {
            http,
            segments: Cache::new(CACHED_VIDEOS, Duration::from_secs(600)),
            votes: Cache::new(CACHED_VIDEOS, HALF_HOUR),
            titles: Cache::new(CACHED_VIDEOS, HALF_HOUR),
        }
    }

    /// The parts of a video that SponsorBlock users marked.
    pub async fn segments(&self, video_id: &str, cfg: &IntegrationsConfig) -> Vec<SkipSegment> {
        let mut categories = cfg.sponsorblock_categories.clone();
        if cfg.sponsorblock_jump_highlight && !categories.iter().any(|category| category == HIGHLIGHT) {
            categories.push(HIGHLIGHT.into());
        }
        if categories.is_empty() {
            return Vec::new();
        }
        let min_duration_s = cfg.sponsorblock_min_duration_s;
        let key = format!("{video_id}:{}:{min_duration_s}", categories.join(","));
        if let Some(known) = self.segments.get(&key) {
            return known;
        }
        let categories = percent_encode(&json!(categories).to_string());
        let url = format!(
            "https://sponsor.ajay.app/api/skipSegments?videoID={}&categories={categories}",
            percent_encode(video_id)
        );
        let found = match self.http.get(&url, Duration::from_millis(1500)).await {
            Ok((200, body)) => parse_sb_segments(&body, min_duration_s),
            Ok((404, _)) => Vec::new(),
            _ => return Vec::new(),
        };
        self.segments.insert(&key, found.clone());
        found
    }

    /// Likes and dislikes as counted by Return YouTube Dislike.
    pub async fn votes(&self, video_id: &str) -> Option<RydVotes> {
        if let Some(known) = self.votes.get(video_id) {
            return known;
        }
        let url = format!("https://returnyoutubedislikeapi.com/votes?videoId={}", percent_encode(video_id));
        let (_, body) = self.http.get(&url, Duration::from_secs(1)).await.ok().filter(|(status, _)| *status == 200)?;
        let votes = serde_json::from_slice(&body).ok();
        self.votes.insert(video_id, votes);
        votes
    }

    /// The title DeArrow users chose.
    pub async fn dearrow_title(&self, video_id: &str, timeout: Duration) -> Option<String> {
        if let Some(known) = self.titles.get(video_id) {
            return known;
        }
        let url = format!("https://sponsor.ajay.app/api/branding?videoID={}", percent_encode(video_id));
        let title = match self.http.get(&url, timeout).await.ok()? {
            (200, body) => parse_dearrow_title(&body),
            (404, _) => None,
            _ => return None,
        };
        self.titles.insert(video_id, title.clone());
        title
    }

    #[cfg(test)]
    pub fn remember_title(&self, video_id: &str, title: &str) {
        self.titles.insert(video_id, Some(title.into()));
    }

    /// Tells the services the user connected about a song.
    pub async fn submit_listen(&self, cfg: &IntegrationsConfig, listen: &Listen) {
        let now = epoch().as_secs();
        let listenbrainz = async {
            if cfg.listenbrainz_token.is_empty() {
                return Ok((200, Default::default()));
            }
            let body = listenbrainz_body(listen, now);
            let token = format!("Token {}", cfg.listenbrainz_token);
            self.post("https://api.listenbrainz.org/1/submit-listens", "application/json", Some(&token), body).await
        };
        let lastfm = async {
            if !cfg.has_lastfm_scrobble() {
                return Ok((200, Default::default()));
            }
            let body = lastfm_body(cfg, listen, now);
            self.post("https://ws.audioscrobbler.com/2.0/", "application/x-www-form-urlencoded", None, body).await
        };
        let (listenbrainz, lastfm) = tokio::join!(listenbrainz, lastfm);
        for (service, result) in [("ListenBrainz", listenbrainz), ("Last.fm", lastfm)] {
            match result {
                Ok((200..=299, _)) => {}
                Ok((status, _)) => eprintln!("[depurate] {service} refused a listen: HTTP status {status}"),
                Err(e) => eprintln!("[depurate] {service} did not get a listen: {e}"),
            }
        }
    }

    async fn post(
        &self,
        url: &str,
        content_type: &str,
        authorization: Option<&str>,
        body: String,
    ) -> Result<(u16, bytes::Bytes), String> {
        self.http.post(url, content_type, authorization, body, Duration::from_secs(5)).await
    }
}

fn listenbrainz_body(listen: &Listen, now: u64) -> String {
    let info = json!({ "duration_ms": listen.duration_ms, "media_player": "Depurate" });
    let track = json!({ "artist_name": listen.artist, "track_name": listen.title, "additional_info": info });
    json!({ "listen_type": "single", "payload": [{ "listened_at": now, "track_metadata": track }] }).to_string()
}

pub fn lastfm_body(cfg: &IntegrationsConfig, listen: &Listen, now: u64) -> String {
    let (duration, timestamp) = ((listen.duration_ms / 1000).max(1).to_string(), now.to_string());
    // In alphabetical order, as the signature requires.
    let params = [
        ("api_key", cfg.lastfm_api_key.as_str()),
        ("artist", &listen.artist),
        ("duration", &duration),
        ("method", "track.scrobble"),
        ("sk", &cfg.lastfm_session_key),
        ("timestamp", &timestamp),
        ("track", &listen.title),
    ];
    let signed: String = params.iter().flat_map(|(key, value)| [*key, *value]).collect();
    let signature = md5_hex((signed + &cfg.lastfm_api_secret).as_bytes());
    let form: String = params.iter().map(|(key, value)| format!("{key}={}&", percent_encode(value))).collect();
    format!("{form}api_sig={signature}&format=json")
}

pub fn parse_sb_segments(body: &[u8], min_duration_s: u32) -> Vec<SkipSegment> {
    #[derive(Deserialize)]
    struct Item {
        segment: [f64; 2],
        category: String,
    }
    let min_ms = (u64::from(min_duration_s) * 1000).max(500);
    let items: Vec<Item> = serde_json::from_slice(body).unwrap_or_default();
    let segments = items.into_iter().map(|Item { segment, category }| {
        let [start_ms, end_ms] = segment.map(|secs| (secs.max(0.0) * 1000.0).round() as u64);
        let end_ms = if category == HIGHLIGHT { start_ms } else { end_ms };
        SkipSegment { start_ms, end_ms, category }
    });
    let mut segments: Vec<_> = segments
        .filter(|s| if s.is_highlight() { s.start_ms >= 1000 } else { s.end_ms > s.start_ms + min_ms })
        .collect();
    segments.sort_by_key(|segment| segment.start_ms);
    segments
}

fn parse_dearrow_title(body: &[u8]) -> Option<String> {
    #[derive(Deserialize)]
    #[serde(default)]
    #[derive(Default)]
    struct Title {
        title: String,
        votes: i64,
        locked: bool,
        original: bool,
    }
    #[derive(Deserialize)]
    struct Branding {
        titles: Vec<Title>,
    }
    let titles = serde_json::from_slice::<Branding>(body).ok()?.titles.into_iter();
    let usable = titles.filter(|t| !t.title.trim().is_empty() && !t.original && (t.locked || t.votes >= 0));
    let best = usable.max_by_key(|t| (t.locked, t.votes))?;
    // A leading ">" marks words whose capital letters must stay as they are.
    let words = best.title.trim().split(' ').map(|word| word.trim_start_matches('>'));
    Some(words.collect::<Vec<_>>().join(" ").trim().to_owned())
}
