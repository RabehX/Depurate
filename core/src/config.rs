//! The settings: reading, checking, changing and saving them.

use std::fs::{self, File};
use std::io::ErrorKind;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::clock::local_minutes;
use crate::files::{make_private_dir, save_private};

pub const DEFAULT_DATA_DIR: &str = "/data/adb/depurate";
pub const PKG_YOUTUBE: &str = "com.google.android.youtube";
pub const PKG_YOUTUBE_MUSIC: &str = "com.google.android.apps.youtube.music";
pub const DEFAULT_AISLIST_URL: &str =
    "https://raw.githubusercontent.com/Override92/AiSList/main/AiSList/aislist_blocklist.txt";
pub const DEFAULT_AISLIST_WARNLIST_URL: &str =
    "https://raw.githubusercontent.com/Override92/AiSList/main/AiSList/aislist_warnlist.txt";
pub const DEFAULT_RULES_URL: &str = "https://raw.githubusercontent.com/RabehX/Depurate/main/rules.json";
pub const DEFAULT_AI_ARTISTS_URL: &str =
    "https://raw.githubusercontent.com/CennoxX/spotify-ai-blocker/main/SpotifyAiArtists.csv";

const MODES: &[&str] = &["normal", "focus", "radio"];
const SPONSORBLOCK_CATEGORIES: [&str; 7] =
    ["sponsor", "selfpromo", "interaction", "intro", "outro", "preview", "filler"];
const REDACTED: &str = "[redacted]";
/// Account keys in `integrations`. They never leave the device.
const SECRETS: [&str; 4] = ["listenbrainz_token", "lastfm_api_key", "lastfm_api_secret", "lastfm_session_key"];

pub fn data_dir() -> PathBuf {
    std::env::var_os("DEPURATE_DATA_DIR").map_or_else(|| DEFAULT_DATA_DIR.into(), PathBuf::from)
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

pub fn rules_path() -> PathBuf {
    data_dir().join("rules.json")
}

pub fn ca_dir() -> PathBuf {
    data_dir().join("ca")
}

pub fn ca_stage_dir() -> PathBuf {
    data_dir().join("cacerts")
}

pub fn socket_path() -> PathBuf {
    data_dir().join("control.sock")
}

/// Written by `service.sh` when the phone kept restarting while the engine ran.
pub fn safe_mode_path() -> PathBuf {
    data_dir().join("safe-mode")
}

pub fn pid_path() -> PathBuf {
    data_dir().join("daemon.pid")
}

/// Declares a group of settings, each with its default. A setting missing from a file gets the default.
macro_rules! settings {
    ($($group:ident { $($name:ident: $kind:ty = $default:expr,)* })*) => {$(
        #[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
        #[serde(default)]
        pub struct $group {
            $(pub $name: $kind,)*
        }

        impl Default for $group {
            fn default() -> Self {
                Self { $($name: $default,)* }
            }
        }
    )*};
}

// webui/src/defaults.json holds the same values for the app; a test compares the two.
settings! {
    Config {
        version: u32 = 1,
        enabled: bool = true,
        mode: String = "normal".into(),
        targets: TargetsConfig = TargetsConfig::default(),
        playback: PlaybackConfig = PlaybackConfig::default(),
        feed: FeedConfig = FeedConfig::default(),
        integrations: IntegrationsConfig = IntegrationsConfig::default(),
        privacy: PrivacyConfig = PrivacyConfig::default(),
        theme: ThemeConfig = ThemeConfig::default(),
        stealth: StealthConfig = StealthConfig::default(),
        ui: UiConfig = UiConfig::default(),
    }

    TargetsConfig {
        youtube: bool = true,
        youtube_music: bool = true,
        extra_packages: Vec<String> = Vec::new(),
    }

    PlaybackConfig {
        block_ads: bool = true,
        background_play: bool = true,
        force_original_audio: bool = true,
        disable_drc_audio: bool = true,
        disable_av1: bool = false,
        disable_vp9: bool = false,
        disable_hdr: bool = false,
        disable_auto_captions: bool = true,
        preferred_caption_lang: String = String::new(),
        secondary_caption_lang: String = String::new(),
        radio_mode: bool = false,
        min_video_height: u32 = 0,
        max_video_height: u32 = 0,
        spoof_4k_dimensions: bool = false,
        skip_content_warning: bool = true,
        disable_continue_watching: bool = true,
        disable_popup_panels: bool = false,
        disable_autoplay: bool = false,
        reverse_playlist: bool = false,
        open_shorts_in_player: bool = false,
        music_audio_only: bool = false,
        music_no_auto_mix: bool = false,
        autoplay_mix_limit: u32 = 0,
        loop_count: u32 = 0,
        remember_live_position: bool = false,
        pause_when_muted: bool = false,
        playback_buffer_ms: u32 = 0,
        disable_fullscreen_gestures: bool = false,
        feed_preview_controls: bool = false,
        spoof_app_version: String = String::new(),
    }

    FeedConfig {
        hide_shorts_tab: bool = true,
        hide_create_button: bool = false,
        hide_subscriptions_tab: bool = false,
        hide_you_tab: bool = false,
        hide_music_samples_tab: bool = false,
        hide_music_upgrade_tab: bool = true,
        hide_music_explore_tab: bool = false,
        start_page: String = "home".into(),
        music_start_page: String = "home".into(),
        form_factor: String = "default".into(),
        hide_shorts_shelves: bool = true,
        hide_feed_ads: bool = true,
        hide_premium_promos: bool = true,
        hide_playables: bool = true,
        hide_community_posts: bool = false,
        hide_mixes: bool = false,
        hide_movies_news: bool = false,
        hide_members_only: bool = false,
        hide_endscreen_cards: bool = true,
        hide_info_cards: bool = true,
        hide_autoplay_preview: bool = false,
        disable_tv_signin_popup: bool = true,
        hide_related_videos: bool = false,
        hide_comments: bool = false,
        hide_channel_watermark: bool = false,
        hide_merch_shopping: bool = true,
        hide_info_panels: bool = false,
        hide_filter_bar: bool = false,
        hide_horizontal_shelves: bool = false,
        hide_live_streams: bool = false,
        hide_live_chat: bool = false,
        hide_comments_preview: bool = false,
        hide_comments_clutter: bool = false,
        hide_description_clutter: bool = false,
        hide_shorts_clutter: bool = false,
        hide_music_shelves: bool = false,
        open_live_avatar_channel: bool = false,
        hide_action_remix: bool = false,
        hide_action_clip: bool = false,
        hide_action_thanks: bool = false,
        hide_action_download: bool = false,
        hide_action_save: bool = false,
        hide_action_share: bool = false,
        hide_action_ask: bool = false,
        hide_action_hype: bool = false,
        hide_join_button: bool = false,
        daily_video_limit: u32 = 0,
        hide_watched_threshold: u8 = 0,
        min_video_duration_min: u32 = 0,
        max_video_duration_min: u32 = 0,
        focus_mode: bool = false,
        blocked_keywords: Vec<String> = Vec::new(),
        custom_filters: Vec<String> = Vec::new(),
        focus_schedule: String = String::new(),
    }

    IntegrationsConfig {
        sponsorblock: bool = true,
        sponsorblock_categories: Vec<String> = SPONSORBLOCK_CATEGORIES.map(String::from).to_vec(),
        sponsorblock_jump_highlight: bool = false,
        sponsorblock_min_duration_s: u32 = 0,
        ryd: bool = true,
        dearrow: bool = false,
        dearrow_thumbnails: bool = false,
        dearrow_thumbnail_mode: String = "off".into(),
        dearrow_timeout_ms: u64 = 500,
        restore_original_titles: bool = false,
        return_youtube_username: String = "off".into(),
        ai_channel_filter: bool = false,
        ai_filter_warnlist: bool = false,
        aislist_url: String = DEFAULT_AISLIST_URL.into(),
        ai_artist_filter: bool = false,
        ai_artists_url: String = DEFAULT_AI_ARTISTS_URL.into(),
        queue_likes_min: u64 = 0,
        listenbrainz_token: String = String::new(),
        lastfm_api_key: String = String::new(),
        lastfm_api_secret: String = String::new(),
        lastfm_session_key: String = String::new(),
        rules_auto_update: bool = true,
        rules_url: String = DEFAULT_RULES_URL.into(),
    }

    PrivacyConfig {
        ghost_mode: bool = false,
        sanitize_share_links: bool = true,
        bypass_link_redirects: bool = true,
        disable_post_history: bool = false,
        bypass_image_region: bool = false,
        channel_whitelist: Vec<String> = Vec::new(),
    }

    ThemeConfig {
        mode: String = "stock".into(),
        custom_bg: String = "#000000".into(),
        custom_surface: String = "#121212".into(),
        seekbar_color: String = String::new(),
        hide_player_button_bg: bool = false,
    }

    StealthConfig {
        dual_stack_ipv6: bool = true,
    }

    UiConfig {
        language: String = "auto".into(),
    }
}

impl IntegrationsConfig {
    /// Last.fm needs all three keys.
    pub fn has_lastfm_scrobble(&self) -> bool {
        ![&self.lastfm_api_key, &self.lastfm_api_secret, &self.lastfm_session_key].into_iter().any(String::is_empty)
    }
}

impl Config {
    pub fn load() -> Self {
        Self::load_from(&config_path())
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = fs::read(path) else { return Self::default() };
        let mut cfg = serde_json::from_slice::<Self>(&raw).unwrap_or_else(|e| {
            eprintln!("[depurate] {} is damaged ({e}); keeping every setting that can still be read", path.display());
            Self::salvage(&raw)
        });
        cfg.normalize();
        cfg
    }

    /// Rebuilds a config from a damaged file, using the default only for values that cannot be read.
    fn salvage(raw: &[u8]) -> Self {
        let mut cfg = Self::default();
        let Ok(Value::Object(root)) = serde_json::from_slice::<Value>(raw) else { return cfg };
        for (key, value) in root {
            if let Value::Object(group) = value {
                for (name, value) in group {
                    let _ = cfg.set(&[&key, &name], value);
                }
            } else {
                let _ = cfg.set(&[&key], value);
            }
        }
        cfg
    }

    /// Changes one existing setting. Nothing changes when the value does not fit.
    fn set(&mut self, path: &[&str], value: Value) -> Result<(), String> {
        let mut root = to_json(self)?;
        let slot = path.iter().try_fold(&mut root, |group, name| group.get_mut(*name));
        *slot.ok_or("unknown setting")? = value;
        *self = serde_json::from_value(root).map_err(|e| format!("invalid value: {e}"))?;
        Ok(())
    }

    /// Copies a config file that cannot be fully read aside, so saving never destroys the only copy.
    fn back_up_if_damaged(path: &Path) -> Result<(), String> {
        let raw = match fs::read(path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("read existing config: {e}")),
        };
        match serde_json::from_slice::<Self>(&raw) {
            Ok(_) => Ok(()),
            Err(_) => save_private(&path.with_extension("json.damaged"), &raw),
        }
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let body = to_json(self)?;
        Self::back_up_if_damaged(path)?;
        save_private(path, format!("{body}\n").as_bytes())
    }

    pub fn update<T>(change: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        Self::update_at(&config_path(), change)
    }

    /// Loads, changes and saves the config under a lock, so changes made at the same time are all kept.
    pub fn update_at<T>(path: &Path, change: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        let _lock = lock_config(path)?;
        let mut cfg = Self::load_from(path);
        let out = change(&mut cfg)?;
        cfg.save_to(path)?;
        Ok(out)
    }

    /// Settings for sharing or backup, without the ListenBrainz and Last.fm keys.
    pub fn export_json(&self) -> Result<String, String> {
        let mut root = to_json(self)?;
        if let Some(integrations) = root["integrations"].as_object_mut() {
            integrations.retain(|name, _| !SECRETS.contains(&name.as_str()));
        }
        serde_json::to_string_pretty(&root).map_err(|e| format!("write the settings: {e}"))
    }

    /// Reads an exported config. Account keys it leaves out or hides keep their value from `current`.
    pub fn from_import(raw: &str, current: &Self) -> Result<Self, String> {
        let root: Value = serde_json::from_str(raw).map_err(|e| format!("invalid config JSON: {e}"))?;
        let mut cfg = Self::deserialize(&root).map_err(|e| format!("invalid config JSON: {e}"))?;
        for ((name, new), old) in SECRETS.iter().zip(cfg.secrets_mut()).zip(current.clone().secrets_mut()) {
            if root["integrations"].get(name).is_none() || new == REDACTED {
                *new = std::mem::take(old);
            }
        }
        cfg.normalize();
        Ok(cfg)
    }

    pub fn get_dot_path(&self, path: &str) -> Result<Value, String> {
        let root = to_json(self)?;
        let value = full_path(path).split('.').try_fold(&root, |group, name| group.get(name));
        value.cloned().ok_or_else(|| format!("unknown config path: {path}"))
    }

    /// Changes one setting and returns the value it got, which may have been moved into the allowed range.
    pub fn set_dot_path(&mut self, path: &str, raw: &str) -> Result<Value, String> {
        let names: Vec<&str> = full_path(path).split('.').collect();
        let value = serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_owned()));
        let mut updated = self.clone();
        updated.set(&names, value).map_err(|e| format!("{path}: {e}"))?;
        updated.normalize();
        *self = updated;
        self.get_dot_path(path)
    }

    /// Switches mode without touching the user's own settings, so leaving a mode restores them.
    pub fn apply_mode(&mut self, mode: &str) -> Result<(), String> {
        if !MODES.contains(&mode) {
            return Err(format!("invalid mode '{mode}' (expected normal, focus, or radio)"));
        }
        self.mode = mode.into();
        self.feed.focus_mode = mode == "focus";
        self.playback.radio_mode = mode == "radio";
        Ok(())
    }

    pub fn hides_shorts_tab(&self) -> bool {
        self.feed.hide_shorts_tab || self.feed.focus_mode
    }

    pub fn hides_shorts_shelves(&self) -> bool {
        self.feed.hide_shorts_shelves || self.feed.focus_mode
    }

    pub fn plays_in_background(&self) -> bool {
        self.playback.background_play || self.playback.radio_mode
    }

    /// Brings every setting into its allowed range. The file and the command line accept anything.
    pub fn normalize(&mut self) {
        let Self { playback, feed, integrations, theme, .. } = self;
        for (choice, allowed) in [
            (&mut self.mode, MODES),
            (&mut theme.mode, &["stock", "amoled", "material_you", "custom"]),
            (&mut feed.start_page, &["home", "subscriptions", "library", "history", "watch_later"]),
            (&mut feed.music_start_page, &["home", "explore", "library", "liked"]),
            (&mut feed.form_factor, &["default", "phone", "tablet", "automotive"]),
            (&mut integrations.return_youtube_username, &["off", "channel_name", "name_and_handle", "handle_and_name"]),
            (&mut integrations.dearrow_thumbnail_mode, &["off", "dearrow", "video_frame"]),
        ] {
            if !allowed.contains(&choice.as_str()) {
                *choice = allowed[0].into();
            }
        }

        for text in [
            &mut playback.spoof_app_version,
            &mut playback.preferred_caption_lang,
            &mut playback.secondary_caption_lang,
            &mut feed.focus_schedule,
            &mut integrations.listenbrainz_token,
            &mut integrations.lastfm_api_key,
            &mut integrations.lastfm_api_secret,
            &mut integrations.lastfm_session_key,
        ] {
            *text = text.trim().to_owned();
        }
        playback.preferred_caption_lang.make_ascii_lowercase();
        playback.secondary_caption_lang.make_ascii_lowercase();
        for list in [&mut feed.blocked_keywords, &mut feed.custom_filters] {
            *list = list.iter().map(|word| word.trim().to_owned()).filter(|word| !word.is_empty()).collect();
        }
        for (url, default) in [
            (&mut integrations.aislist_url, DEFAULT_AISLIST_URL),
            (&mut integrations.rules_url, DEFAULT_RULES_URL),
            (&mut integrations.ai_artists_url, DEFAULT_AI_ARTISTS_URL),
        ] {
            if url.trim().is_empty() {
                *url = default.into();
            }
        }

        playback.max_video_height = playback.max_video_height.min(4320);
        let highest = if playback.max_video_height > 0 { playback.max_video_height } else { 4320 };
        playback.min_video_height = playback.min_video_height.min(highest);
        if playback.playback_buffer_ms > 0 {
            playback.playback_buffer_ms = playback.playback_buffer_ms.clamp(5000, 120_000);
        }
        feed.hide_watched_threshold = feed.hide_watched_threshold.min(100);
        integrations.sponsorblock_min_duration_s = integrations.sponsorblock_min_duration_s.min(300);
        integrations.dearrow_timeout_ms = match integrations.dearrow_timeout_ms {
            0 => IntegrationsConfig::default().dearrow_timeout_ms,
            ms => ms.clamp(100, 3000),
        };
    }

    pub fn enabled_packages(&self) -> Vec<String> {
        let own = [(self.targets.youtube, PKG_YOUTUBE), (self.targets.youtube_music, PKG_YOUTUBE_MUSIC)];
        let own = own.into_iter().filter(|(is_on, _)| *is_on).map(|(_, package)| package);
        let extra = self.targets.extra_packages.iter().map(|package| package.trim()).filter(|name| !name.is_empty());
        let mut packages: Vec<String> = Vec::new();
        for package in own.chain(extra) {
            if !packages.iter().any(|known| known == package) {
                packages.push(package.into());
            }
        }
        packages
    }

    pub fn is_channel_whitelisted(&self, id: &str) -> bool {
        !id.is_empty() && self.privacy.channel_whitelist.iter().any(|known| known.eq_ignore_ascii_case(id))
    }

    pub fn has_any_action_button_hidden(&self) -> bool {
        let feed = &self.feed;
        feed.hide_action_remix
            || feed.hide_action_clip
            || feed.hide_action_thanks
            || feed.hide_action_download
            || feed.hide_action_save
            || feed.hide_action_share
            || feed.hide_action_ask
            || feed.hide_action_hype
    }

    pub fn effective_dearrow_thumb_mode(&self) -> &str {
        let settings = &self.integrations;
        match settings.dearrow_thumbnail_mode.as_str() {
            "off" if settings.dearrow && settings.dearrow_thumbnails => "dearrow",
            mode => mode,
        }
    }

    /// Focus mode is on, or its schedule says it is time.
    pub fn is_focus_active(&self) -> bool {
        self.feed.focus_mode || is_focus_schedule_active(&self.feed.focus_schedule, local_minutes())
    }

    /// Hides account keys, and what the user blocks or supports. For reports, which people post in public.
    pub fn redact(&mut self) {
        for secret in self.secrets_mut() {
            if !secret.is_empty() {
                *secret = REDACTED.into();
            }
        }
        let lists =
            [&mut self.feed.blocked_keywords, &mut self.feed.custom_filters, &mut self.privacy.channel_whitelist];
        for list in lists.into_iter().filter(|list| !list.is_empty()) {
            *list = vec![format!("[{} hidden]", list.len())];
        }
    }

    /// In the order of `SECRETS`.
    fn secrets_mut(&mut self) -> [&mut String; 4] {
        let keys = &mut self.integrations;
        [
            &mut keys.listenbrainz_token,
            &mut keys.lastfm_api_key,
            &mut keys.lastfm_api_secret,
            &mut keys.lastfm_session_key,
        ]
    }
}

fn to_json(cfg: &Config) -> Result<Value, String> {
    serde_json::to_value(cfg).map_err(|e| format!("write the settings: {e}"))
}

/// Accepts both 35 and 0.35.
fn full_path(path: &str) -> &str {
    match path {
        "rules.url" | "rules_url" => "integrations.rules_url",
        "rules.auto_update" => "integrations.rules_auto_update",
        path => path,
    }
}

fn lock_config(path: &Path) -> Result<File, String> {
    if let Some(folder) = path.parent() {
        make_private_dir(folder).map_err(|e| format!("mkdir {}: {e}", folder.display()))?;
    }
    let mut options = File::options();
    let file = options.write(true).create(true).truncate(false).mode(0o600).open(path.with_extension("lock"));
    let file = file.map_err(|e| format!("open config lock: {e}"))?;
    file.lock().map_err(|e| format!("lock config: {e}"))?;
    Ok(file)
}

/// `schedule` looks like `22:00-07:00` and may pass midnight.
pub fn is_focus_schedule_active(schedule: &str, now: u16) -> bool {
    let minutes = |time: &str| {
        let (hour, minute) = time.trim().split_once(':')?;
        let (hour, minute) = (hour.parse::<u16>().ok()?, minute.parse::<u16>().ok()?);
        (hour < 24 && minute < 60).then_some(hour * 60 + minute)
    };
    let Some((start, end)) = schedule.split_once('-') else { return false };
    match (minutes(start), minutes(end)) {
        (Some(start), Some(end)) if start <= end => (start..end).contains(&now),
        (Some(start), Some(end)) => now >= start || now < end,
        _ => false,
    }
}
