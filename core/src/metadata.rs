//! Looks up original titles and channel names. No account is involved.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};

use crate::cache::Cache;
use crate::http_client::{percent_encode, SharedHttpClient};
use crate::sync::lock;

const DAY: Duration = Duration::from_secs(24 * 3600);
const MAX_PENDING: usize = 40;
const API: &str = "https://youtubei.googleapis.com/youtubei/v1";

pub struct MetadataResolver {
    http: SharedHttpClient,
    /// By video ID. `None` means there is no title to be had.
    titles: Cache<Option<String>>,
    /// Channel names by lowercase handle.
    names: Cache<Option<String>>,
    /// Titles and handles being fetched right now.
    pending: Mutex<HashSet<String>>,
}

impl MetadataResolver {
    pub fn new(http: SharedHttpClient) -> Self {
        Self { http, titles: Cache::new(1000, DAY), names: Cache::new(2000, 7 * DAY), pending: Mutex::default() }
    }

    pub fn knows_title(&self, video_id: &str) -> bool {
        self.titles.contains(video_id)
    }

    pub fn cached_name(&self, handle: &str) -> Option<String> {
        self.names.get(&normalize(handle)).flatten()
    }

    #[cfg(test)]
    pub fn remember_name(&self, handle: &str, name: &str) {
        self.names.insert(&normalize(handle), Some(name.into()));
    }

    /// Fetches what a page was missing, so the next page has it.
    pub async fn prefetch(&self, handles: &[String], video_ids: &[String]) {
        for handle in handles {
            self.look_up_name(handle).await;
        }
        for id in video_ids {
            if !self.knows_title(id) && self.claim(id) {
                self.original_title(id, Duration::from_millis(1200)).await;
                self.release(id);
            }
        }
    }

    pub async fn look_up_name(&self, handle: &str) {
        let key = normalize(handle);
        if !self.names.contains(&key) && self.claim(&key) {
            self.fetch_name(&key).await;
            self.release(&key);
        }
    }

    fn claim(&self, key: &str) -> bool {
        let mut pending = lock(&self.pending);
        pending.len() < MAX_PENDING && pending.insert(key.to_owned())
    }

    fn release(&self, key: &str) {
        lock(&self.pending).remove(key);
    }

    pub async fn original_title(&self, video_id: &str, timeout: Duration) -> Option<String> {
        if let Some(known) = self.titles.get(video_id) {
            return known;
        }
        let watch_url = percent_encode(&format!("https://www.youtube.com/watch?v={video_id}"));
        let url = format!("https://www.youtube.com/oembed?format=json&url={watch_url}");
        let title = match self.http.get(&url, timeout).await.ok()? {
            (200, body) => text_at(&body, "/title"),
            // Not embeddable: ask the way the app does.
            (401 | 403, _) => {
                let client = json!({ "clientName": "ANDROID", "clientVersion": "21.50.522", "hl": "en", "gl": "US" });
                let request = json!({ "context": { "client": client }, "videoId": video_id });
                self.ask("player", "videoDetails.title", &request, timeout).await.ok()?
            }
            _ => return None,
        };
        self.titles.insert(video_id, title.clone());
        title
    }

    async fn fetch_name(&self, handle: &str) -> Option<()> {
        let timeout = Duration::from_millis(1500);
        let client = json!({ "clientName": "MWEB", "clientVersion": "2.20250101.00.00", "hl": "en", "gl": "US" });
        let context = json!({ "client": client });
        let request = json!({ "context": context, "url": format!("https://www.youtube.com/{handle}") });
        let channel = self.ask("navigation/resolve_url", "endpoint.browseEndpoint.browseId", &request, timeout).await;
        let name = match channel.ok()?.filter(|id| id.starts_with("UC")) {
            Some(id) => {
                let request = json!({ "context": context, "browseId": id });
                self.ask("browse", "metadata.channelMetadataRenderer.title", &request, timeout).await.ok()?
            }
            None => None,
        };
        self.names.insert(handle, name);
        Some(())
    }

    /// Requests a single text field. `Err` means the answer is not known, so it must not be cached.
    async fn ask(&self, method: &str, field: &str, request: &Value, timeout: Duration) -> Result<Option<String>, ()> {
        let url = format!("{API}/{method}?prettyPrint=false&fields={field}");
        match self.http.post(&url, "application/json", None, request.to_string(), timeout).await {
            Ok((200, body)) => Ok(text_at(&body, &format!("/{}", field.replace('.', "/")))),
            _ => Err(()),
        }
    }
}

fn normalize(handle: &str) -> String {
    handle.trim().trim_start_matches('/').to_ascii_lowercase()
}

fn text_at(body: &[u8], pointer: &str) -> Option<String> {
    let json: Value = serde_json::from_slice(body).ok()?;
    let text = json.pointer(pointer)?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}
