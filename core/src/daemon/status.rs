//! What the app and the command line show about the daemon.

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use serde::Serialize;

use crate::apps::{target_statuses, TargetStatus};
use crate::ca::{read_ca_hash, system_stores_untouched};
use crate::channel_list::{ChannelList, AISLIST, AI_ARTISTS};
use crate::config::{safe_mode_path, Config};
use crate::daily::DailyTracker;
use crate::mutator::MutationOutcome;
use crate::net::detect_net_backend;
use crate::ns_mount::ca_stage_ready;
use crate::rro::is_rro_supported;
use crate::rules::Rules;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Declares the counters once: as atomics for the daemon and as plain numbers for the status.
macro_rules! counters {
    ($($name:ident),* $(,)?) => {
        #[derive(Default)]
        pub struct LiveStats { $(pub $name: AtomicU64),* }

        #[derive(Debug, Default, Clone, Serialize)]
        pub struct Counters { $(pub $name: u64),* }

        impl LiveStats {
            pub fn read(&self) -> Counters {
                Counters { $($name: self.$name.load(Relaxed)),* }
            }
        }
    };
}

counters! {
    requests_total, requests_mutated, passthrough_conns, sni_parse_misses,
    ads_blocked, shorts_filtered, ai_channels_filtered, shorts_rewritten,
    ryd_injected, dearrow_applied, titles_restored, usernames_resolved,
    segments_skipped, time_saved_ms,
}

impl LiveStats {
    pub fn record_outcome(&self, outcome: &MutationOutcome) {
        for (counter, amount) in [
            (&self.ads_blocked, outcome.ads_blocked),
            (&self.shorts_filtered, outcome.shorts_filtered),
            (&self.ai_channels_filtered, outcome.ai_channels_filtered),
            (&self.shorts_rewritten, outcome.shorts_rewritten),
            (&self.ryd_injected, outcome.ryd_injected),
            (&self.dearrow_applied, outcome.dearrow_applied),
            (&self.titles_restored, outcome.titles_restored),
            (&self.usernames_resolved, outcome.usernames_resolved),
        ] {
            counter.fetch_add(amount, Relaxed);
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct StatsSnapshot {
    #[serde(flatten)]
    pub counters: Counters,
    pub ai_list_entries: usize,
    pub ai_artists_entries: usize,
    pub daily_videos_today: u32,
    pub daily_video_limit: u32,
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct SleepTimerStatus {
    pub active: bool,
    pub until_epoch_ms: u64,
    pub remaining_s: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AbLoopStatus {
    pub active: bool,
    pub mode: &'static str,
    pub a_ms: u64,
    pub b_ms: u64,
}

impl Default for AbLoopStatus {
    fn default() -> Self {
        Self { active: false, mode: "off", a_ms: 0, b_ms: 0 }
    }
}

impl AbLoopStatus {
    pub fn new(mode: &str, a_ms: u64, b_ms: u64) -> Self {
        match mode {
            "ab" if b_ms > a_ms => Self { active: true, mode: "ab", a_ms, b_ms },
            "video" => Self { active: true, mode: "video", ..Self::default() },
            _ => Self::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct StatusPayload {
    pub version: &'static str,
    pub running: bool,
    pub paused: bool,
    pub state: &'static str,
    pub mode: String,
    pub pid: u32,
    pub rss_kb: u64,
    pub uptime_s: u64,
    pub api_level: u32,
    pub ca_mode: &'static str,
    pub ca_hash: String,
    pub ca_mounted: bool,
    pub system_clean: bool,
    pub net_backend: &'static str,
    pub rules_version: u32,
    pub rro_supported: bool,
    pub theme_mode: String,
    pub media_engine_running: bool,
    pub listen_addr: String,
    pub targets: Vec<TargetStatus>,
    pub stats: StatsSnapshot,
    pub sleep_timer: SleepTimerStatus,
    pub ab_loop: AbLoopStatus,
}

/// The parts of a status that need no running daemon.
pub struct Offline<'a> {
    pub cfg: &'a Config,
    pub rules: &'a Rules,
    pub api_level: u32,
    pub net_backend: &'static str,
    pub aislist: &'a ChannelList,
    pub ai_artists: &'a ChannelList,
    pub daily: &'a DailyTracker,
}

impl Offline<'_> {
    pub fn status(&self) -> StatusPayload {
        let Self { cfg, rules, api_level, net_backend, .. } = *self;
        let ca_hash = read_ca_hash().unwrap_or_default();
        StatusPayload {
            version: VERSION,
            running: false,
            paused: !cfg.enabled,
            state: if safe_mode_path().exists() { "safe_mode" } else { "offline" },
            mode: cfg.mode.clone(),
            pid: 0,
            rss_kb: 0,
            uptime_s: 0,
            api_level,
            ca_mode: if ca_hash.is_empty() { "missing" } else { "per_pid_ns" },
            ca_mounted: ca_stage_ready(&ca_hash),
            system_clean: system_stores_untouched(&ca_hash),
            ca_hash,
            net_backend,
            rules_version: rules.version,
            rro_supported: is_rro_supported(api_level),
            theme_mode: cfg.theme.mode.clone(),
            media_engine_running: false,
            listen_addr: String::new(),
            targets: target_statuses(cfg),
            stats: StatsSnapshot {
                counters: Counters::default(),
                ai_list_entries: self.aislist.len(),
                ai_artists_entries: self.ai_artists.len(),
                daily_videos_today: self.daily.count_today(),
                daily_video_limit: cfg.feed.daily_video_limit,
            },
            sleep_timer: SleepTimerStatus::default(),
            ab_loop: AbLoopStatus::default(),
        }
    }
}

/// What a running engine is doing. It is "unrouted" when the network rules could not be set, because
/// then the apps go straight to the internet and nothing is filtered.
pub fn engine_state(paused: bool, net_backend: &str, apps: usize) -> &'static str {
    match net_backend {
        _ if paused => "paused",
        "none" if apps > 0 => "unrouted",
        _ => "active",
    }
}

/// The status when no daemon answers.
pub fn offline_status(cfg: &Config) -> StatusPayload {
    Offline {
        cfg,
        rules: &Rules::load(),
        api_level: crate::apps::detect_api_level(),
        net_backend: detect_net_backend(),
        aislist: &ChannelList::load(&AISLIST),
        ai_artists: &ChannelList::load(&AI_ARTISTS),
        daily: &DailyTracker::load(),
    }
    .status()
}

pub fn memory_kb() -> u64 {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:"));
    line.and_then(|line| line.split_whitespace().next()?.parse().ok()).unwrap_or(0)
}
