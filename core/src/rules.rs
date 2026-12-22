// SPDX-License-Identifier: GPL-3.0-or-later
// Declarative Litho `.eml` component identifiers include patterns derived from
// MorpheApp/morphe-patches v2.6.0 (GPL-3.0, commit 38d7674), adapted for wire-level Protobuf filtering.

use std::fs;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::rules_path;
use crate::files::{is_stale, save_private};
use crate::http_client::{SharedHttpClient, MAX_ANSWER_BYTES};

const MAX_AGE: Duration = Duration::from_secs(24 * 3600);

pub const ALLOWED_INTERCEPT_HOSTS: &[&str] = &["youtubei.googleapis.com"];
pub const ALLOWED_GHOST_HOSTS: &[&str] = &["www.youtube.com", "s.youtube.com"];
pub const ALLOWED_ONESIE_BLOCK_HOSTS: &[&str] = &["redirector.googlevideo.com"];

pub const DEFAULT_RULES_JSON: &str = include_str!("../../rules.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rules {
    pub version: u32,
    pub intercept_hosts: Vec<String>,
    pub ghost_hosts: Vec<String>,
    pub onesie_block_hosts: Vec<String>,
    pub ad_block_hosts: Vec<String>,
    pub ghost_drop_paths: Vec<String>,
    pub ad_block_paths: Vec<String>,
    pub guide: GuideRules,
    pub player: PlayerRules,
    pub feed: FeedRules,
    pub ryd: RydRules,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuideRules {
    pub items_field: u32,
    pub pivot_bar_ext: u32,
    pub tab_field: u32,
    pub shorts_marker: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerRules {
    pub ad_fields: Vec<u32>,
    pub ad_extensions: Vec<u32>,
    pub promo_message_fields: Vec<u32>,
    pub onesie_fields: Vec<u32>,
    pub you_there_ext: u32,
    pub playability_field: u32,
    pub bg_field: u32,
    pub bg_ext: u32,
    pub miniplayer_field: u32,
    pub miniplayer_ext: u32,
    pub streaming_data_field: u32,
    pub adaptive_format_field: u32,
    pub captions_field: u32,
    pub captions_ext: u32,
    pub video_details_field: u32,
    pub player_config_field: u32,
    pub annotations_fields: Vec<u32>,
    pub annotations_extensions: Vec<u32>,
    pub endscreen_fields: Vec<u32>,
    pub endscreen_extensions: Vec<u32>,
    pub infocard_fields: Vec<u32>,
    pub infocard_extensions: Vec<u32>,
    pub hdr_itags: Vec<u64>,
    pub vp9_itags: Vec<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeedRules {
    pub ad_extensions: Vec<u32>,
    pub element_renderer_ext: u32,
    pub section_list_ext: u32,
    pub rich_section_ext: u32,
    pub shorts_markers: Vec<String>,
    pub ad_markers: Vec<String>,
    pub premium_promo_markers: Vec<String>,
    pub playables_markers: Vec<String>,
    pub community_post_markers: Vec<String>,
    pub movies_news_markers: Vec<String>,
    pub members_only_markers: Vec<String>,
    pub popup_ad_panel_ids: Vec<String>,
    pub infocard_litho_markers: Vec<String>,
    pub comment_section_markers: Vec<String>,
    pub merch_shopping_markers: Vec<String>,
    pub info_panel_markers: Vec<String>,
    pub live_chat_markers: Vec<String>,
    pub comments_clutter_markers: Vec<String>,
    pub description_clutter_markers: Vec<String>,
    pub shorts_clutter_markers: Vec<String>,
    pub music_shelves_markers: Vec<String>,
    pub max_item_bytes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RydRules {
    pub framework_updates_field: u32,
    pub video_like_entity_ext: u32,
    pub legacy_like_entity_ext: u32,
}

impl Default for Rules {
    fn default() -> Self {
        serde_json::from_str(DEFAULT_RULES_JSON).expect("embedded DEFAULT_RULES_JSON must be valid")
    }
}

fn merge_json(base: &mut Value, overlay: Value) {
    match (base, overlay) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                merge_json(b.entry(k).or_insert(Value::Null), v);
            }
        }
        (b, o) => *b = o,
    }
}

impl Rules {
    pub fn load() -> Self {
        Self::load_from(&rules_path())
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version < 1 {
            return Err("rules version must be >= 1".into());
        }
        if self.intercept_hosts.is_empty() || self.intercept_hosts.iter().all(|h| h.trim().is_empty()) {
            return Err("rules intercept_hosts must be non-empty".into());
        }
        if self.feed.ad_markers.iter().all(|m| m.trim().is_empty()) {
            return Err("rules feed.ad_markers must be non-empty".into());
        }
        Ok(())
    }

    /// Hard-locks interception, ghost, and onesie host lists to immutable allowlists
    /// so remote or modified rules.json can never intercept non-YouTube domains.
    pub fn sanitize(&mut self) {
        let pin = |list: &mut Vec<String>, allowed: &[&str]| {
            list.retain(|h| allowed.iter().any(|a| h.eq_ignore_ascii_case(a)));
            if list.is_empty() {
                *list = allowed.iter().map(|s| (*s).to_string()).collect();
            }
        };
        pin(&mut self.intercept_hosts, ALLOWED_INTERCEPT_HOSTS);
        pin(&mut self.ghost_hosts, ALLOWED_GHOST_HOSTS);
        pin(&mut self.onesie_block_hosts, ALLOWED_ONESIE_BLOCK_HOSTS);
    }

    /// Reads rules written for this version or any other: unknown fields are ignored, and missing ones keep the
    /// built-in value. So fields may be added or removed, but the type of an existing one must never change.
    pub fn from_json(raw: &str) -> Result<Self, String> {
        let invalid = |e: serde_json::Error| format!("invalid rules JSON: {e}");
        let written: Value = serde_json::from_str(raw).map_err(invalid)?;
        if written.get("version").is_none() {
            return Err("not a rules file: it has no version".into());
        }
        let mut all: Value = serde_json::from_str(DEFAULT_RULES_JSON).map_err(invalid)?;
        merge_json(&mut all, written);
        // Going through text again keeps the binary 36 KB smaller than `from_value`.
        let mut rules: Rules = serde_json::from_str(&all.to_string()).map_err(invalid)?;
        rules.validate()?;
        rules.sanitize();
        Ok(rules)
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else { return Self::default() };
        Self::from_json(&raw).unwrap_or_else(|e| {
            eprintln!("[depurate] using the built-in rules: {e}");
            Self::default()
        })
    }

    /// Whether it is time to download the rules again.
    pub fn is_cache_stale() -> bool {
        is_stale(&rules_path(), MAX_AGE)
    }

    pub async fn refresh_from_remote(http: &SharedHttpClient, url: &str) -> Result<Self, String> {
        Self::refresh_from_remote_to(http, url, &rules_path()).await
    }

    pub async fn refresh_from_remote_to(http: &SharedHttpClient, url: &str, path: &Path) -> Result<Self, String> {
        let body = http.download(url, Duration::from_secs(10), MAX_ANSWER_BYTES).await?;
        let rules = Self::from_json(std::str::from_utf8(&body).map_err(|e| format!("rules UTF-8: {e}"))?)?;
        rules.save_to(path)?;
        Ok(rules)
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let body = serde_json::to_string(self).map_err(|e| format!("serialize rules: {e}"))?;
        save_private(path, format!("{body}\n").as_bytes())
    }

    pub fn should_drop_ghost_path(&self, path: &str) -> bool {
        self.ghost_drop_paths.iter().any(|prefix| path.starts_with(prefix))
    }

    pub fn should_block_ad_path(&self, path: &str) -> bool {
        self.ad_block_paths.iter().any(|prefix| path.starts_with(prefix))
    }
}
