//! Community lists of AI-made channels and artists. They are downloaded at runtime, never bundled.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use arc_swap::ArcSwap;

use crate::config::{data_dir, Config, DEFAULT_AISLIST_WARNLIST_URL};
use crate::files::{is_stale, save_private};
use crate::http_client::SharedHttpClient;
use crate::mutator::ids::{
    BROWSE_ENDPOINT, BROWSE_EP_TAG, COMMAND, MENU_HEADER, MENU_HEADER_TAG, MUSIC_ROW, MUSIC_ROW_TAG,
};
use crate::proto::{contains_bytes, fields, find_path, has_any};

const MAX_LIST_BYTES: usize = 5 * 1024 * 1024;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15);

pub struct ListKind {
    pub name: &'static str,
    max_age: Duration,
    /// Lines start with the name of an artist, not with a channel.
    has_names: bool,
    is_enabled: fn(&Config) -> bool,
    urls: fn(&Config) -> Vec<String>,
}

/// Channels that publish AI-made videos.
pub static AISLIST: ListKind = ListKind {
    name: "aislist",
    max_age: Duration::from_secs(4 * 3600),
    has_names: false,
    is_enabled: |cfg| cfg.integrations.ai_channel_filter,
    urls: |cfg| {
        let main = cfg.integrations.aislist_url.trim();
        let warnlist = main.replace("aislist_blocklist.txt", "aislist_warnlist.txt");
        let warnlist = if warnlist == main { DEFAULT_AISLIST_WARNLIST_URL.into() } else { warnlist };
        std::iter::once(main.to_owned()).chain(cfg.integrations.ai_filter_warnlist.then_some(warnlist)).collect()
    },
};

/// Artists that publish AI-made music.
pub static AI_ARTISTS: ListKind = ListKind {
    name: "ai-artists",
    max_age: Duration::from_secs(24 * 3600),
    has_names: true,
    is_enabled: |cfg| cfg.integrations.ai_artist_filter,
    urls: |cfg| vec![cfg.integrations.ai_artists_url.trim().to_owned()],
};

/// A list kept in memory as hashes, which takes far less room than the text.
pub struct ChannelList {
    kind: &'static ListKind,
    path: PathBuf,
    entries: ArcSwap<HashSet<u64>>,
}

impl ChannelList {
    pub fn load(kind: &'static ListKind) -> Self {
        Self::load_from(kind, data_dir().join(format!("{}.cache", kind.name)))
    }

    pub fn load_from(kind: &'static ListKind, path: PathBuf) -> Self {
        let list = Self { kind, path, entries: ArcSwap::default() };
        list.reload();
        list
    }

    /// Reads the saved copy again.
    pub fn reload(&self) {
        self.replace(&fs::read_to_string(&self.path).unwrap_or_default());
    }

    pub fn replace(&self, text: &str) {
        self.entries.store(Arc::new(self.kind.parse(text)));
    }

    pub fn len(&self) -> usize {
        self.entries.load().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn is_stale(&self) -> bool {
        is_stale(&self.path, self.kind.max_age)
    }

    pub fn needs_download(&self, cfg: &Config) -> bool {
        (self.kind.is_enabled)(cfg) && self.is_stale()
    }

    /// Downloads the list again. Only the first address has to work.
    pub async fn download(&self, http: &SharedHttpClient, cfg: &Config) -> Result<usize, String> {
        let mut text = String::new();
        for (index, url) in (self.kind.urls)(cfg).iter().enumerate() {
            match http.download(url, DOWNLOAD_TIMEOUT, MAX_LIST_BYTES).await {
                Ok(bytes) => text += &(String::from_utf8_lossy(&bytes) + "\n"),
                Err(e) if index == 0 => return Err(e),
                Err(_) => {}
            }
        }
        if self.kind.parse(&text).is_empty() {
            return Err(format!("the downloaded {} list has no valid entries", self.kind.name));
        }
        save_private(&self.path, text.as_bytes())?;
        self.replace(&text);
        Ok(self.len())
    }

    /// Whether a feed item belongs to, or links to, someone on the list.
    pub fn matches_item(&self, item: &[u8]) -> bool {
        let entries = self.entries.load();
        match self.kind.has_names {
            _ if entries.is_empty() => false,
            true => names_artist(item, &entries, 40),
            false => links_to_channel(item, &entries, 25),
        }
    }
}

impl ListKind {
    fn parse(&self, text: &str) -> HashSet<u64> {
        let lines = text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with(['!', '#']));
        if !self.has_names {
            return lines.filter_map(|line| channel_hash(line.as_bytes())).collect();
        }
        // A name with a comma in it is in quotes.
        let name = |line: &'_ str| match line.strip_prefix('"').and_then(|rest| rest.split_once('"')) {
            Some((name, _)) => name.trim().to_owned(),
            None => line.split([',', '\t']).next().unwrap_or_default().trim().to_owned(),
        };
        lines.map(name).filter(|name| name.len() >= 2).map(|name| fnv1a(name.as_bytes())).collect()
    }
}

fn links_to_channel(buf: &[u8], entries: &HashSet<u64>, depth_left: u8) -> bool {
    depth_left > 0
        && contains_bytes(buf, BROWSE_EP_TAG)
        && fields(buf).any(|f| match f.as_borrowed_bytes() {
            // An endpoint names the channel by ID (2) or by handle (4).
            Some(endpoint) if f.number == BROWSE_ENDPOINT => fields(endpoint)
                .filter(|f| matches!(f.number, 2 | 4))
                .filter_map(|f| channel_hash(f.as_borrowed_bytes()?))
                .any(|hash| entries.contains(&hash)),
            Some(val) => links_to_channel(val, entries, depth_left - 1),
            None => false,
        })
}

/// YouTube Music repeats the title (1) and the second line (3) of each item above its menu, such as "Artist • Year".
/// Only that line is compared, because a real artist can have a song with the same name as someone on the list.
fn names_artist(buf: &[u8], entries: &HashSet<u64>, depth_left: u8) -> bool {
    let is_listed = |name: &[u8]| entries.contains(&fnv1a(name.trim_ascii()));
    let is_match = |num: u32, val: &[u8]| match num {
        MENU_HEADER => find_path(val, &[3, 1])
            .and_then(|line| std::str::from_utf8(line).ok())
            .is_some_and(|line| line.split('•').any(|part| is_listed(part.as_bytes()))),
        // An artist's own row opens their channel (4).
        MUSIC_ROW => {
            find_path(val, &[1, 2]).is_some_and(is_listed)
                && find_path(val, &[1, 4, COMMAND, BROWSE_ENDPOINT, 2]).is_some_and(|page| page.starts_with(b"UC"))
        }
        _ => false,
    };
    depth_left > 0
        && has_any(buf, &[MENU_HEADER_TAG, MUSIC_ROW_TAG])
        && fields(buf)
            .filter_map(|f| Some((f.number, f.as_borrowed_bytes()?)))
            .any(|(num, val)| is_match(num, val) || names_artist(val, entries, depth_left - 1))
}

/// Hash of a channel ID (`UC…`) or a handle (`@…`).
fn channel_hash(raw: &[u8]) -> Option<u64> {
    let id = raw.trim_ascii();
    if id.len() == 24 && id.starts_with(b"UC") {
        // Channel IDs are the only entries where case matters.
        return Some(id.iter().fold(FNV_START, |hash, &b| fnv1a_step(hash, b)));
    }
    let handle = &id[id.iter().take_while(|&&b| b == b'/').count()..];
    (handle.len() >= 2 && handle[0] == b'@').then(|| fnv1a(handle))
}

const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

fn fnv1a_step(hash: u64, byte: u8) -> u64 {
    (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
}

/// FNV-1a over the lowercase form.
fn fnv1a(text: &[u8]) -> u64 {
    text.iter().fold(FNV_START, |hash, b| fnv1a_step(hash, b.to_ascii_lowercase()))
}
