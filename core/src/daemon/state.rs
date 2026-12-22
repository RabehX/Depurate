//! Everything the daemon's tasks share, and how new settings take effect.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arc_swap::ArcSwap;
use serde_json::{json, Value};
use tokio::sync::{watch, Mutex as AsyncMutex, Notify};

use crate::apps::enabled_uids;
use crate::cache::Cache;
use crate::channel_list::{ChannelList, AISLIST, AI_ARTISTS};
use crate::clock::epoch_ms;
use crate::config::Config;
use crate::daemon::routing::Routing;
use crate::daemon::status::{
    engine_state, memory_kb, AbLoopStatus, LiveStats, Offline, SleepTimerStatus, StatusPayload,
};
use crate::daily::DailyTracker;
use crate::http_client::SharedHttpClient;
use crate::integrations::IntegrationsClient;
use crate::ipc::IpcRequest;
use crate::media::MediaController;
use crate::metadata::MetadataResolver;
use crate::mutator::{Policy, Wanted};
use crate::ns_mount::attach_ca_to_running_apps;
use crate::rules::Rules;
use crate::sockets::destroy_target_sockets;
use crate::sync::lock;

/// Facts about the device that stay the same while the daemon runs.
#[derive(Debug, Clone)]
pub struct Host {
    pub api_level: u32,
    pub ca_hash: String,
    pub listen_addr: String,
    pub has_ipv6: bool,
    pub net_backend: &'static str,
}

/// The address of a stream stops working after this time.
const STREAM_LIFETIME: Duration = Duration::from_secs(6 * 3600);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase {
    Running,
    Stopping,
    Failed(String),
}

pub struct DaemonState {
    pub host: Host,
    pub stats: LiveStats,
    pub http: SharedHttpClient,
    pub integrations: IntegrationsClient,
    pub metadata: MetadataResolver,
    pub daily: DailyTracker,
    pub aislist: ChannelList,
    pub ai_artists: ChannelList,
    pub media: MediaController,
    pub routing: Routing,
    pub session: WatchSession,
    /// What to ask the server of each video for, by the name of its stream.
    pub wanted_formats: Cache<Arc<Wanted>>,
    pub uids_changed: Notify,
    policy: ArcSwap<Policy>,
    paused: AtomicBool,
    active_uids: ArcSwap<Vec<u32>>,
    phase: watch::Sender<Phase>,
    started: Instant,
    sleep_until_ms: AtomicU64,
    ab_loop: Mutex<AbLoopStatus>,
    applying: Mutex<()>,
    attaching: AsyncMutex<()>,
}

impl DaemonState {
    pub fn new(cfg: Config, rules: Rules, http: SharedHttpClient, host: Host) -> Self {
        Self {
            stats: LiveStats::default(),
            integrations: IntegrationsClient::new(http.clone()),
            metadata: MetadataResolver::new(http.clone()),
            http,
            daily: DailyTracker::load(),
            aislist: ChannelList::load(&AISLIST),
            ai_artists: ChannelList::load(&AI_ARTISTS),
            media: MediaController::new(),
            routing: Routing::new(host.has_ipv6, host.net_backend),
            session: WatchSession::default(),
            wanted_formats: Cache::new(200, STREAM_LIFETIME),
            uids_changed: Notify::new(),
            paused: AtomicBool::new(!cfg.enabled),
            policy: ArcSwap::from_pointee(Policy::new(Arc::new(cfg), Arc::new(rules))),
            active_uids: ArcSwap::default(),
            phase: watch::Sender::new(Phase::Running),
            started: Instant::now(),
            sleep_until_ms: AtomicU64::new(0),
            ab_loop: Mutex::default(),
            applying: Mutex::default(),
            attaching: AsyncMutex::default(),
            host,
        }
    }

    pub fn policy(&self) -> Arc<Policy> {
        self.policy.load_full()
    }

    /// The policy to filter with, or `None` while paused.
    pub fn active_policy(&self) -> Option<Arc<Policy>> {
        (!self.is_paused()).then(|| self.policy())
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Relaxed)
    }

    pub fn active_uids(&self) -> Arc<Vec<u32>> {
        self.active_uids.load_full()
    }

    /// Reads the saved settings and rules again and makes them take effect everywhere.
    pub fn reload(self: &Arc<Self>) {
        self.apply(Config::load(), Rules::load());
    }

    pub fn apply(self: &Arc<Self>, cfg: Config, rules: Rules) {
        let _one_at_a_time = lock(&self.applying);
        let policy = Arc::new(Policy::new(Arc::new(cfg), Arc::new(rules)));
        self.policy.store(Arc::clone(&policy));
        self.media.configure(&policy.cfg);
        let was_paused = self.paused.swap(!policy.cfg.enabled, Relaxed);
        if policy.cfg.enabled {
            if let Err(e) = self.route(was_paused) {
                eprintln!("[depurate] network routing failed: {e}");
            }
        } else {
            self.routing.detach();
        }
        self.refresh_lists(&policy.cfg);
    }

    /// Routes the installed apps through the proxy. Their open connections are closed when they
    /// may have been made without it.
    pub fn route(&self, had_direct_connections: bool) -> Result<&'static str, String> {
        let cfg = &self.policy().cfg;
        let uids = enabled_uids(cfg);
        let changed = **self.active_uids.load() != uids;
        self.active_uids.store(Arc::new(uids.clone()));
        let backend = self.routing.apply(&uids, cfg.stealth.dual_stack_ipv6)?;
        if changed {
            self.uids_changed.notify_one();
        }
        if changed || had_direct_connections {
            destroy_target_sockets(&uids);
        }
        Ok(backend)
    }

    /// Downloads the community lists that are turned on and out of date.
    fn refresh_lists(self: &Arc<Self>, cfg: &Arc<Config>) {
        if !self.aislist.needs_download(cfg) && !self.ai_artists.needs_download(cfg) {
            return;
        }
        let (state, cfg) = (Arc::clone(self), Arc::clone(cfg));
        tokio::spawn(async move {
            for list in [&state.aislist, &state.ai_artists] {
                if list.needs_download(&cfg) {
                    if let Err(e) = list.download(&state.http, &cfg).await {
                        eprintln!("[depurate] {e}");
                    }
                }
            }
        });
    }

    /// Makes sure every running target app trusts the proxy.
    pub async fn attach_apps(self: &Arc<Self>) {
        let uids = self.active_uids();
        if self.is_paused() || uids.is_empty() {
            return;
        }
        let _one_at_a_time = self.attaching.lock().await;
        let state = Arc::clone(self);
        let attach = move || attach_ca_to_running_apps(&uids, state.host.api_level, &state.host.ca_hash);
        if let Err(e) = tokio::task::spawn_blocking(attach).await {
            eprintln!("[depurate] attaching the certificate failed: {e}");
        }
    }

    pub fn stop(&self) {
        self.phase.send_replace(Phase::Stopping);
    }

    /// Stops the daemon because a part it cannot do without is gone. The service script starts it again.
    pub fn fail(&self, reason: String) {
        self.phase.send_if_modified(|phase| {
            let is_first = *phase == Phase::Running;
            if is_first {
                *phase = Phase::Failed(reason);
            }
            is_first
        });
    }

    /// Waits until the daemon is told to stop, or a part of it fails.
    pub async fn stopped(&self) -> Result<(), String> {
        let mut phase = self.phase.subscribe();
        let ended = phase.wait_for(|phase| *phase != Phase::Running).await;
        match ended.as_deref() {
            Ok(Phase::Failed(reason)) => Err(reason.clone()),
            _ => Ok(()),
        }
    }

    fn sleep_timer(&self) -> SleepTimerStatus {
        let until_epoch_ms = self.sleep_until_ms.load(Relaxed);
        match until_epoch_ms.checked_sub(epoch_ms()) {
            Some(left) if left > 0 => SleepTimerStatus { active: true, until_epoch_ms, remaining_s: left / 1000 },
            _ => SleepTimerStatus::default(),
        }
    }

    pub fn set_sleep_timer(&self, minutes: u64) -> SleepTimerStatus {
        let until = match minutes {
            0 => 0,
            _ => epoch_ms().saturating_add(minutes.saturating_mul(60_000)),
        };
        self.sleep_until_ms.store(until, Relaxed);
        self.media.set_sleep(until);
        self.sleep_timer()
    }

    pub fn set_ab_loop(&self, ab_loop: AbLoopStatus) {
        self.media.set_loop(&ab_loop);
        *lock(&self.ab_loop) = ab_loop;
    }

    pub fn status(&self) -> StatusPayload {
        let policy = self.policy();
        let offline = Offline {
            cfg: &policy.cfg,
            rules: &policy.rules,
            api_level: self.host.api_level,
            net_backend: self.routing.backend(),
            aislist: &self.aislist,
            ai_artists: &self.ai_artists,
            daily: &self.daily,
        };
        let mut status = offline.status();
        status.stats.counters = self.stats.read();
        let paused = self.is_paused();
        StatusPayload {
            running: true,
            paused,
            state: engine_state(paused, status.net_backend, self.active_uids().len()),
            pid: std::process::id(),
            rss_kb: memory_kb(),
            uptime_s: self.started.elapsed().as_secs(),
            media_engine_running: self.media.is_running(),
            listen_addr: self.host.listen_addr.clone(),
            sleep_timer: self.sleep_timer(),
            ab_loop: lock(&self.ab_loop).clone(),
            ..status
        }
    }

    /// Answers one command from `depurate-ctl`.
    pub fn handle(self: &Arc<Self>, request: IpcRequest) -> Value {
        match request {
            IpcRequest::Status => return json!(self.status()),
            IpcRequest::Reload => self.reload(),
            IpcRequest::ReloadLists => [&self.aislist, &self.ai_artists].into_iter().for_each(ChannelList::reload),
            IpcRequest::SleepTimer { minutes } => {
                let timer = self.set_sleep_timer(minutes);
                return json!({ "ok": true, "active": timer.active, "until_epoch_ms": timer.until_epoch_ms, "minutes": minutes });
            }
            IpcRequest::AbLoop { mode, a_ms, b_ms } => {
                let ab_loop = AbLoopStatus::new(&mode, a_ms, b_ms);
                self.set_ab_loop(ab_loop.clone());
                let AbLoopStatus { active, mode, a_ms, b_ms } = ab_loop;
                return json!({ "ok": true, "active": active, "mode": mode, "a_ms": a_ms, "b_ms": b_ms });
            }
            IpcRequest::DailyReset => {
                if let Err(e) = self.daily.reset_today() {
                    return json!({ "ok": false, "error": e });
                }
            }
            IpcRequest::Shutdown => self.stop(),
        }
        json!({ "ok": true })
    }
}

/// What is being watched. Some options depend on what came before.
#[derive(Default)]
pub struct WatchSession {
    video_id: Mutex<Option<String>>,
    last_browse_ms: AtomicU64,
    opened_ms: AtomicU64,
}

impl WatchSession {
    pub fn video_id(&self) -> Option<String> {
        lock(&self.video_id).clone()
    }

    pub fn set_video_id(&self, id: &str) {
        *lock(&self.video_id) = Some(id.to_owned());
    }

    /// Notes a page load, and says whether it is among the first ones after the app was opened, which shows in the app
    /// having been quiet before.
    pub fn is_app_start(&self, now_ms: u64) -> bool {
        const QUIET_MS: u64 = 30_000;
        const OPENING_MS: u64 = 3000;
        let last = self.last_browse_ms.swap(now_ms, Relaxed);
        if now_ms.saturating_sub(last) >= QUIET_MS {
            self.opened_ms.store(now_ms, Relaxed);
        }
        now_ms.saturating_sub(self.opened_ms.load(Relaxed)) < OPENING_MS
    }
}
