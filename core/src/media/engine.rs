//! Decides when to seek or pause a player. It keeps no clock and calls no system service itself.

use std::collections::{HashMap, HashSet};

use crate::config::Config;
use crate::integrations::{Listen, SkipSegment};

/// How long to wait before looking again, at most.
const IDLE_MS: i64 = 2000;
const PLAYING_MS: i64 = 1000;
/// Closer to the start or end than this counts as being there.
const START_MS: i64 = 5000;
const END_MS: i64 = 600;

/// What a player reported about itself.
#[derive(Debug, Clone)]
pub struct PlayerState {
    pub app: String,
    pub playing: bool,
    pub pausable: bool,
    /// Position when the report was made, or -1 when unknown.
    pub position_ms: i64,
    /// When the report was made, in milliseconds since boot.
    pub updated_ms: i64,
    pub speed: f32,
}

impl PlayerState {
    pub fn position_at(&self, now: i64) -> Option<i64> {
        let elapsed = if self.updated_ms > 0 { (now - self.updated_ms).max(0) } else { 0 };
        let speed = if self.speed >= 0.0 { f64::from(self.speed) } else { 1.0 };
        (self.position_ms >= 0).then(|| self.position_ms + (elapsed as f64 * speed) as i64)
    }
}

/// What the engine can do to the players.
pub trait Players {
    fn seek(&mut self, app: &str, to_ms: i64) -> bool;
    fn pause(&mut self, app: &str);
    fn is_muted(&mut self) -> bool;
    /// Where a stream without an end is. `PlayerState` says 0 for those.
    fn live_position(&mut self, app: &str) -> Option<i64>;
}

/// The two clocks a decision depends on.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub since_boot_ms: i64,
    pub epoch_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineEvent {
    Skipped { category: String, saved_ms: u64 },
    SleepTriggered,
    LoopFinished,
    Listened(Listen),
}

/// The video the app loaded last.
#[derive(Debug, Clone, Default)]
pub struct Track {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub duration_ms: u64,
    pub is_live: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LoopMode {
    #[default]
    Off,
    Video,
    Between {
        a_ms: i64,
        b_ms: i64,
    },
}

#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub enabled: bool,
    pub apps: Vec<String>,
    pub skip_segments: bool,
    pub jump_to_highlight: bool,
    /// How often a loop repeats. 0 means without end.
    pub loop_limit: u32,
    pub remember_live_position: bool,
    pub pause_when_muted: bool,
    pub report_listens: bool,
}

impl Settings {
    pub fn new(cfg: &Config) -> Self {
        Self {
            enabled: cfg.enabled,
            apps: cfg.enabled_packages(),
            skip_segments: cfg.integrations.sponsorblock,
            jump_to_highlight: cfg.integrations.sponsorblock_jump_highlight,
            loop_limit: cfg.playback.loop_count,
            remember_live_position: cfg.playback.remember_live_position,
            pause_when_muted: cfg.playback.pause_when_muted,
            report_listens: !cfg.integrations.listenbrainz_token.is_empty() || cfg.integrations.has_lastfm_scrobble(),
        }
    }

    fn uses_segments(&self) -> bool {
        self.skip_segments || self.jump_to_highlight
    }
}

/// The last jump back of a loop. Players keep reporting the old position for a moment.
#[derive(Debug)]
struct Jump {
    app: String,
    at_ms: i64,
    report_ms: i64,
    quiet_ms: i64,
}

#[derive(Default)]
pub struct MediaEngine {
    settings: Settings,
    track: Track,
    /// Segments, and the video they belong to.
    segments: (String, Vec<SkipSegment>),
    loop_mode: LoopMode,
    sleep_until_ms: u64,

    /// When each segment was skipped, by its place in the list.
    skipped: HashMap<usize, i64>,
    jumped_to_highlight: HashSet<String>,
    last_jump: Option<Jump>,
    repeats: u32,
    live_positions: HashMap<String, i64>,
    live_restored: bool,
    live_checked_ms: Option<i64>,
    muted_checked_ms: Option<i64>,
    was_muted: bool,
    listened: HashSet<String>,
}

/// Where a player is while the engine decides, including jumps it just made.
struct Playhead<'a> {
    app: &'a str,
    position: i64,
    has_jumped: bool,
}

impl Playhead<'_> {
    fn jump(&mut self, to_ms: i64) {
        self.position = to_ms;
        self.has_jumped = true;
    }
}

impl MediaEngine {
    pub fn configure(&mut self, settings: Settings) {
        self.settings = settings;
    }

    pub fn set_track(&mut self, track: Track) {
        if track.video_id != self.track.video_id {
            self.repeats = 0;
        }
        self.live_restored = false;
        self.track = track;
    }

    pub fn set_segments(&mut self, video_id: String, segments: Vec<SkipSegment>) {
        if video_id != self.segments.0 {
            self.skipped.clear();
        }
        self.segments = (video_id, segments);
    }

    pub fn set_loop(&mut self, mode: LoopMode) {
        self.loop_mode = mode;
        self.last_jump = None;
        self.repeats = 0;
    }

    /// Pauses everything at this time. 0 turns the timer off.
    pub fn set_sleep(&mut self, until_ms: u64) {
        self.sleep_until_ms = until_ms;
    }

    /// Whether some option may need the players soon.
    pub fn is_needed(&self) -> bool {
        self.settings.enabled && (self.settings.uses_segments() || self.watches_always())
    }

    /// Whether there is something to do right now.
    pub fn has_work(&self) -> bool {
        self.settings.enabled && (!self.current_segments().is_empty() || self.watches_always())
    }

    fn watches_always(&self) -> bool {
        self.sleep_until_ms > 0
            || self.loop_mode != LoopMode::Off
            || self.settings.remember_live_position
            || self.settings.pause_when_muted
            || self.settings.report_listens
    }

    /// The segments of the current video. Those of the previous one stay loaded until new ones arrive.
    fn current_segments(&self) -> &[SkipSegment] {
        let (video_id, segments) = &self.segments;
        if self.settings.uses_segments() && *video_id == self.track.video_id {
            segments
        } else {
            &[]
        }
    }

    pub fn handles(&self, app: &str) -> bool {
        self.settings.apps.iter().any(|handled| handled == app)
    }

    /// Acts on what the players report. Returns how many milliseconds later to look again.
    pub fn tick(&mut self, states: &[PlayerState], now: Now, players: &mut dyn Players) -> (u64, Vec<EngineEvent>) {
        let mut events = Vec::new();
        let states: Vec<&PlayerState> = states.iter().filter(|state| self.handles(&state.app)).collect();
        if self.sleep_until_ms > 0 && now.epoch_ms >= self.sleep_until_ms {
            self.sleep_until_ms = 0;
            states.iter().filter(|state| state.pausable).for_each(|state| players.pause(&state.app));
            events.push(EngineEvent::SleepTriggered);
        }
        if self.settings.pause_when_muted {
            self.pause_if_muted(&states, now.since_boot_ms, players);
        }
        let mut wait = IDLE_MS;
        for state in states.into_iter().filter(|state| state.playing) {
            wait = wait.min(self.follow(state, now.since_boot_ms, players, &mut events));
        }
        if self.sleep_until_ms > 0 {
            wait = wait.min(self.sleep_until_ms.saturating_sub(now.epoch_ms) as i64);
        }
        (wait as u64, events)
    }

    /// Pauses once when the volume reaches zero. The user can still press play while it stays there.
    fn pause_if_muted(&mut self, states: &[&PlayerState], now: i64, players: &mut dyn Players) {
        let playing: Vec<_> = states.iter().filter(|state| state.playing && state.pausable).collect();
        if playing.is_empty() || self.muted_checked_ms.is_some_and(|checked| now - checked < 2000) {
            return;
        }
        self.muted_checked_ms = Some(now);
        let was_muted = std::mem::replace(&mut self.was_muted, players.is_muted());
        if self.was_muted && !was_muted {
            playing.iter().for_each(|state| players.pause(&state.app));
        }
    }

    /// Handles one playing app. Returns when it needs attention again.
    fn follow(
        &mut self,
        state: &PlayerState,
        now: i64,
        players: &mut dyn Players,
        events: &mut Vec<EngineEvent>,
    ) -> i64 {
        if !self.has_work() {
            return IDLE_MS;
        }
        let Some(position) = state.position_at(now) else { return PLAYING_MS };
        let mut head = Playhead { app: &state.app, position, has_jumped: false };
        self.restore_live_position(&state.app, now, players);
        events.extend(self.listen_at(position));

        let loop_end = self.loop_end();
        if loop_end.is_some_and(|end| position >= end && !self.just_jumped(state, now)) {
            events.extend(self.repeat(&mut head, state, now, players));
        }
        events.extend(self.jump_to_highlight(&mut head, position, players));
        let next_segment = self.skip_segments(&mut head, now, players, events);

        let next = loop_end.into_iter().filter(|&end| end > head.position).chain(next_segment).min();
        let speed = if state.speed > 0.05 { f64::from(state.speed) } else { 1.0 };
        let wait = next.map_or(PLAYING_MS, |next| {
            let left = ((next - head.position).max(0) as f64 / speed) as i64;
            (left - 150).clamp(150, PLAYING_MS)
        });
        wait.max(if head.has_jumped { 200 } else { 0 })
    }

    /// Goes back to where a live stream was left, once each time it is opened.
    fn restore_live_position(&mut self, app: &str, now: i64, players: &mut dyn Players) {
        let id = &self.track.video_id;
        let is_live = self.track.is_live || self.track.duration_ms == 0;
        let pause_ms = if self.live_restored { 5000 } else { 1000 };
        let is_early = self.live_checked_ms.is_some_and(|checked| now - checked < pause_ms);
        if !self.settings.remember_live_position || !is_live || id.is_empty() || is_early {
            return;
        }
        self.live_checked_ms = Some(now);
        let Some(position) = players.live_position(app) else { return };
        // A stream opens at its latest moment, which is always later than where it was left.
        let left_at = self.live_positions.get(id).filter(|_| !self.live_restored).copied();
        let position = match left_at {
            Some(left_at) if position < left_at => return, // The player still reports the previous video.
            Some(left_at) if position - left_at >= START_MS && players.seek(app, left_at) => left_at,
            _ => position,
        };
        self.live_restored = true;
        make_room(self.live_positions.len(), 64, || self.live_positions.clear());
        self.live_positions.insert(id.clone(), position);
    }

    /// Counts a song as listened to at half its length, or after four minutes.
    fn listen_at(&mut self, position: i64) -> Option<EngineEvent> {
        let Track { video_id, title, artist, duration_ms, .. } = &self.track;
        let is_song = *duration_ms >= 30_000 && ![video_id, title, artist].into_iter().any(String::is_empty);
        let is_heard = position >= (*duration_ms as i64 / 2).min(240_000);
        if !self.settings.report_listens || !is_song || !is_heard || self.listened.contains(video_id) {
            return None;
        }
        make_room(self.listened.len(), 128, || self.listened.clear());
        self.listened.insert(video_id.clone());
        let (artist, title) = (artist.clone(), title.clone());
        Some(EngineEvent::Listened(Listen { artist, title, duration_ms: *duration_ms }))
    }

    /// Where the loop jumps back: just before the end, since the app would start the next video there.
    fn loop_end(&self) -> Option<i64> {
        let duration = self.track.duration_ms as i64;
        match self.loop_mode {
            LoopMode::Off => None,
            LoopMode::Video => (duration > 1000).then_some(duration - END_MS),
            LoopMode::Between { a_ms, b_ms } if duration > a_ms + END_MS => Some(b_ms.min(duration - END_MS)),
            LoopMode::Between { b_ms, .. } => Some(b_ms),
        }
    }

    fn just_jumped(&self, state: &PlayerState, now: i64) -> bool {
        self.last_jump.as_ref().filter(|jump| jump.app == state.app).is_some_and(|jump| {
            let age = now - jump.at_ms;
            let is_old_report = state.updated_ms > 0 && state.updated_ms == jump.report_ms;
            age < jump.quiet_ms || (is_old_report && age < 1500)
        })
    }

    fn repeat(
        &mut self,
        head: &mut Playhead,
        state: &PlayerState,
        now: i64,
        players: &mut dyn Players,
    ) -> Option<EngineEvent> {
        if self.settings.loop_limit > 0 && self.repeats >= self.settings.loop_limit {
            self.set_loop(LoopMode::Off);
            return Some(EngineEvent::LoopFinished);
        }
        self.repeats += 1;
        let (start, quiet_ms) = match self.loop_mode {
            LoopMode::Between { a_ms, b_ms } => (a_ms, ((b_ms - a_ms) / 2).clamp(400, 1000)),
            _ => (0, 1500),
        };
        players.seek(head.app, start);
        head.jump(start);
        self.last_jump = Some(Jump { app: state.app.clone(), at_ms: now, report_ms: state.updated_ms, quiet_ms });
        None
    }

    fn jump_to_highlight(
        &mut self,
        head: &mut Playhead,
        position: i64,
        players: &mut dyn Players,
    ) -> Option<EngineEvent> {
        let id = &self.track.video_id;
        let is_start = position < START_MS && !head.has_jumped;
        if !self.settings.jump_to_highlight || !is_start || self.jumped_to_highlight.contains(id) {
            return None;
        }
        let highlights = self.current_segments().iter().filter(|segment| segment.is_highlight());
        let segment = highlights.map(|s| (s.start_ms as i64, s.category.clone())).find(|(at, _)| *at >= START_MS);
        let (target, category) = segment?;
        make_room(self.jumped_to_highlight.len(), 128, || self.jumped_to_highlight.clear());
        self.jumped_to_highlight.insert(self.track.video_id.clone());
        players.seek(head.app, target).then(|| {
            head.jump(target);
            EngineEvent::Skipped { category, saved_ms: (target - position) as u64 }
        })
    }

    /// Skips the segment being played. Returns where the next one starts.
    fn skip_segments(
        &mut self,
        head: &mut Playhead,
        now: i64,
        players: &mut dyn Players,
        events: &mut Vec<EngineEvent>,
    ) -> Option<i64> {
        self.skipped.retain(|_, skipped_ms| now - *skipped_ms < 5000);
        if !self.settings.skip_segments {
            return None;
        }
        // Sent to the very end, the app would hang instead of going on to the next video.
        let last = if self.track.duration_ms > 0 { self.track.duration_ms as i64 - END_MS } else { i64::MAX };
        let mut skipped = std::mem::take(&mut self.skipped);
        let mut next = None;
        for (index, segment) in self.current_segments().iter().enumerate() {
            let (start, end) = (segment.start_ms as i64, last.min(segment.end_ms as i64));
            if segment.is_highlight() || end <= head.position || skipped.contains_key(&index) {
                continue;
            }
            // Skipping the last moment would only stutter.
            let tail = if end - start > 1000 { 250 } else { 0 };
            if head.has_jumped || head.position < start || head.position >= end - tail {
                next = Some(start.max(head.position));
                break;
            }
            skipped.insert(index, now);
            if players.seek(head.app, end) {
                let saved_ms = (end - head.position) as u64;
                events.push(EngineEvent::Skipped { category: segment.category.clone(), saved_ms });
            }
            head.jump(end);
        }
        self.skipped = skipped;
        next
    }
}

/// Empties a collection that has grown to its limit. Losing old entries does no harm here.
fn make_room(len: usize, limit: usize, clear: impl FnOnce()) {
    if len >= limit {
        clear();
    }
}
