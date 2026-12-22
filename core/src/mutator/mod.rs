// SPDX-License-Identifier: GPL-3.0-or-later
// Level 1 filter patterns adapted from MorpheApp/morphe-patches v2.6.0 (GPL-3.0, commit 38d7674).
//! Edits InnerTube messages. This is the pure core: bytes and settings in, bytes and a report out.
//! No I/O happens here, so a response can be processed on any thread.

mod action_buttons;
mod badges;
mod classify;
mod feed;
mod guide;
pub mod ids;
mod links;
mod meta;
mod player;
mod reel;
mod request;
mod rewrite;
mod search;
mod shopping;
mod streaming;
mod watch_next;

use std::borrow::Cow;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use crate::channel_list::ChannelList;
use crate::config::Config;
use crate::metadata::MetadataResolver;
use crate::rules::Rules;

pub use meta::{describe_response, is_mix, VideoMeta};
pub use request::{choose_formats, mutate_outgoing_request, needs_outgoing_request_mutation, STREAM};
pub use streaming::{stream_chosen_by_server, Wanted};

#[cfg(test)]
pub use {
    action_buttons::hide_action_buttons,
    badges::{parse_duration, video_duration_secs, watch_progress_pct},
    ids::*,
    links::{clean_text_links, clean_url},
    rewrite::{open_live_avatar_channels, open_shorts_in_player, use_dearrow_thumbnails, use_global_image_host},
    watch_next::format_compact_count,
};

/// Settings and rules compiled once, so filtering a response needs no setup work.
pub struct Policy {
    pub cfg: Arc<Config>,
    pub rules: Arc<Rules>,
    /// Some enabled option only works on responses that do not carry an inline video stream.
    pub strip_onesie: bool,
    filters: classify::Filters,
}

impl Policy {
    pub fn new(cfg: Arc<Config>, rules: Arc<Rules>) -> Self {
        Self {
            strip_onesie: needs_full_responses(&cfg),
            filters: classify::Filters::new(&cfg, &rules.feed),
            cfg,
            rules,
        }
    }
}

/// Lists and caches that live outside the settings.
#[derive(Clone, Copy, Default)]
pub struct Lookups<'a> {
    pub aislist: Option<&'a ChannelList>,
    pub ai_artists: Option<&'a ChannelList>,
    pub metadata: Option<&'a MetadataResolver>,
}

/// Facts fetched from other services before editing starts.
#[derive(Debug, Default, Clone)]
pub struct ExternalEnrichment {
    pub ryd_dislikes: Option<u64>,
    pub ryd_likes: Option<u64>,
    pub dearrow_title: Option<String>,
    pub original_title: Option<String>,
    /// `(watched, limit)` once today's limit is used up.
    pub daily_limit_blocked: Option<(u32, u32)>,
    /// The title as the page shows it, for a part of the page that does not name it.
    pub shown_title: Option<String>,
}

/// What an edit did, for the counters and the debug log.
#[derive(Debug, Default, Clone)]
pub struct MutationOutcome {
    pub mutated: bool,
    pub ads_blocked: u64,
    pub shorts_filtered: u64,
    pub ai_channels_filtered: u64,
    pub ryd_injected: u64,
    pub dearrow_applied: u64,
    pub titles_restored: u64,
    pub usernames_resolved: u64,
    pub shorts_rewritten: u64,
    pub onesie_stripped: u64,
    pub uncached: Uncached,
    pub wanted: Option<Wanted>,
    pub notes: Vec<String>,
}

/// Names to look up, so that they are known for the next page.
#[derive(Default, Clone)]
pub struct Uncached {
    pub handles: Vec<String>,
    pub video_ids: Vec<String>,
}

/// For the debug log, which people share. So it does not say which channels and videos they are.
impl fmt::Debug for Uncached {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} handles, {} videos", self.handles.len(), self.video_ids.len())
    }
}

impl MutationOutcome {
    fn note(&mut self, text: impl Into<String>) {
        self.notes.push(text.into());
    }

    fn note_count(&mut self, label: &str, count: u64) {
        if count > 0 {
            self.notes.push(format!("{label}={count}"));
        }
    }
}

/// Everything one edit needs to know.
#[derive(Clone, Copy)]
struct Ctx<'a> {
    policy: &'a Policy,
    cfg: &'a Config,
    rules: &'a Rules,
    enr: &'a ExternalEnrichment,
    lookups: Lookups<'a>,
    /// Focus mode is on right now, by switch or by schedule.
    focus: bool,
}

impl<'a> Ctx<'a> {
    fn blocks_any_ads(&self) -> bool {
        self.cfg.playback.block_ads || self.cfg.feed.hide_feed_ads
    }

    /// The title to show instead of the uploader's, and whether it comes from DeArrow.
    fn new_title(&self) -> Option<(&'a str, bool)> {
        let on = &self.cfg.integrations;
        let dearrow = self.enr.dearrow_title.as_deref().filter(|_| on.dearrow).map(|title| (title, true));
        let original = self.enr.original_title.as_deref().filter(|_| on.restore_original_titles);
        dearrow.or(original.map(|title| (title, false))).filter(|(title, _)| !title.is_empty())
    }
}

/// A message being edited: borrowed until something actually changes.
struct Draft<'a>(Cow<'a, [u8]>);

impl Deref for Draft<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl<'a> Draft<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self(Cow::Borrowed(buf))
    }

    /// Takes over an edit, if there was one.
    fn replace(&mut self, edited: Option<Vec<u8>>) -> bool {
        let changed = edited.is_some();
        if let Some(new) = edited {
            self.0 = Cow::Owned(new);
        }
        changed
    }

    /// Like `replace`, for edits that count their hits.
    fn apply(&mut self, edited: Option<(Vec<u8>, u64)>) -> u64 {
        let (new, hits) = edited.unzip();
        self.replace(new);
        hits.unwrap_or(0)
    }

    fn finish(self) -> Option<Vec<u8>> {
        match self.0 {
            Cow::Owned(new) => Some(new),
            Cow::Borrowed(_) => None,
        }
    }
}

type Mutator = fn(&[u8], &Ctx, &mut MutationOutcome) -> Option<Vec<u8>>;

fn mutator_for(path: &str) -> Option<Mutator> {
    Some(match path.strip_prefix("/youtubei/v1/")? {
        "guide" => guide::mutate_guide,
        "player" => player::mutate_player,
        "player/heartbeat" => player::mutate_heartbeat,
        "get_watch" => player::mutate_get_watch,
        "streaming_browse" => feed::mutate_streaming_browse,
        "browse" | "search" => feed::mutate_browse,
        "next" => |buf, ctx, o| watch_next::mutate_watch_next(buf, None, ctx, o),
        "navigation/resolve_url" => reel::mutate_resolve_url,
        "reel/reel_watch_sequence" => reel::mutate_watch_sequence,
        "reel/reel_item_watch" => reel::mutate_item_watch,
        "share/get_share_panel" => links::mutate_share_panel,
        #[cfg(test)]
        "test/crash" => |_, _, _| panic!("a mistake in an edit"),
        _ => return None,
    })
}

pub fn can_mutate_response(path: &str) -> bool {
    mutator_for(path).is_some()
}

/// Edits one decompressed response. Returns `None` when it should be passed on unchanged.
pub fn mutate_response(
    path: &str,
    buf: &[u8],
    policy: &Policy,
    enr: &ExternalEnrichment,
    lookups: Lookups<'_>,
) -> (Option<Vec<u8>>, MutationOutcome) {
    let mut outcome = MutationOutcome::default();
    let (cfg, rules) = (&*policy.cfg, &*policy.rules);
    let ctx = Ctx { policy, cfg, rules, enr, lookups, focus: cfg.is_focus_active() };
    let edited = mutator_for(path).and_then(|mutate| mutate(buf, &ctx, &mut outcome));
    outcome.mutated = edited.is_some();
    (edited, outcome)
}

/// "Onesie" responses carry the player data and the first video bytes in one encrypted blob.
/// Any option that edits player data needs them turned off.
fn needs_full_responses(cfg: &Config) -> bool {
    let (p, f, i) = (&cfg.playback, &cfg.feed, &cfg.integrations);
    let playback = p.block_ads
        || cfg.plays_in_background()
        || p.force_original_audio
        || p.disable_drc_audio
        || p.disable_av1
        || p.disable_vp9
        || p.disable_hdr
        || p.music_audio_only
        || p.music_no_auto_mix
        || p.autoplay_mix_limit > 0
        || p.remember_live_position
        || p.playback_buffer_ms > 0
        || p.disable_fullscreen_gestures
        || p.feed_preview_controls
        || p.min_video_height > 0
        || p.max_video_height > 0
        || p.disable_auto_captions
        || !p.preferred_caption_lang.is_empty()
        || !p.secondary_caption_lang.is_empty()
        || p.disable_continue_watching
        || p.disable_autoplay
        || p.reverse_playlist;
    let feed = f.daily_video_limit > 0
        || f.hide_endscreen_cards
        || f.hide_info_cards
        || f.hide_autoplay_preview
        || f.hide_channel_watermark;
    let integrations = i.sponsorblock
        || i.sponsorblock_jump_highlight
        || i.ryd
        || i.dearrow
        || i.restore_original_titles
        || cfg.effective_dearrow_thumb_mode() != "off"
        || i.queue_likes_min > 0
        || !i.listenbrainz_token.is_empty()
        || i.has_lastfm_scrobble();
    playback || feed || integrations
}
