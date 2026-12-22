//! Controls the players: SponsorBlock skips, loops, the sleep timer and listen reports.
//!
//! Calls to other processes can take long, so they run on a thread of their own. The rest of the daemon
//! only sends it messages and never waits for it.

mod binder;
mod dex_abi;
mod engine;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tokio::runtime::Handle;

use crate::apps::detect_api_level;
use crate::clock::{epoch_ms, since_boot_ms};
use crate::config::Config;
use crate::daemon::{AbLoopStatus, DaemonState};
use crate::integrations::SkipSegment;
use crate::sync::lock;

use binder::{Binder, Remote, Session};
use dex_abi::{resolve_media_binder_abi, MediaBinderAbi};
use engine::{EngineEvent, LoopMode, MediaEngine, Now, PlayerState, Players, Settings};

pub use engine::Track;

#[cfg(test)]
pub mod testing {
    pub use super::binder::{decode_playback_state, decode_session_token_list, ParcelRead};
    pub use super::dex_abi::{fallback_abi, PartialAbi};
    pub use super::engine::*;
    pub use super::{parse_dumped_position, parse_media_volume_is_zero};
}

enum Message {
    Configure(Settings),
    Track(Track),
    Segments(String, Vec<SkipSegment>),
    Loop(LoopMode),
    Sleep(u64),
    Quit,
}

pub struct MediaController {
    messages: Sender<Message>,
    /// Taken by the worker when it starts.
    inbox: Mutex<Option<Receiver<Message>>>,
    is_active: Arc<AtomicBool>,
}

impl MediaController {
    pub fn new() -> Self {
        let (messages, inbox) = channel();
        Self { messages, inbox: Mutex::new(Some(inbox)), is_active: Arc::default() }
    }

    /// Starts the thread. If it ever crashes, the daemon restarts as a whole.
    pub fn start_worker(&self, state: &Arc<DaemonState>) -> Result<(), String> {
        let Some(inbox) = lock(&self.inbox).take() else { return Ok(()) };
        let runtime = Handle::current();
        let worker = Worker { inbox, runtime, state: Arc::clone(state), is_active: Arc::clone(&self.is_active) };
        let thread = std::thread::Builder::new().name("depurate-media".into()).stack_size(256 * 1024);
        let run = move || {
            let result = catch_unwind(AssertUnwindSafe(|| worker.run()));
            worker.is_active.store(false, Relaxed);
            match result {
                Ok(Ok(())) => {}
                Ok(Err(e)) => eprintln!("[depurate] native media binder unavailable ({e}); media controller idle"),
                Err(_) => worker.state.fail("the media controller crashed".into()),
            }
        };
        thread.spawn(run).map(drop).map_err(|e| format!("start media thread: {e}"))
    }

    pub fn is_running(&self) -> bool {
        self.is_active.load(Relaxed)
    }

    pub fn configure(&self, cfg: &Config) {
        self.send(Message::Configure(Settings::new(cfg)));
    }

    pub fn set_track(&self, track: Track) {
        self.send(Message::Track(track));
    }

    pub fn set_segments(&self, video_id: String, segments: Vec<SkipSegment>) {
        self.send(Message::Segments(video_id, segments));
    }

    pub fn set_loop(&self, ab_loop: &AbLoopStatus) {
        self.send(Message::Loop(match ab_loop.mode {
            "video" => LoopMode::Video,
            "ab" => LoopMode::Between { a_ms: ab_loop.a_ms as i64, b_ms: ab_loop.b_ms as i64 },
            _ => LoopMode::Off,
        }));
    }

    pub fn set_sleep(&self, until_epoch_ms: u64) {
        self.send(Message::Sleep(until_epoch_ms));
    }

    pub fn quit(&self) {
        self.send(Message::Quit);
    }

    fn send(&self, message: Message) {
        // Without a media service there is no worker to hear this, which is fine.
        let _ = self.messages.send(message);
    }
}

struct Worker {
    inbox: Receiver<Message>,
    runtime: Handle,
    state: Arc<DaemonState>,
    is_active: Arc<AtomicBool>,
}

impl Worker {
    fn run(&self) -> Result<(), String> {
        let abi = resolve_media_binder_abi(self.state.host.api_level);
        debug!("media abi {abi:?}");
        let binder = Binder::load(abi)?;
        let mut service = Service { binder: &binder, manager: None, may_list_all_users: true };
        let mut engine = MediaEngine::default();
        loop {
            let wait = engine.is_needed().then(|| {
                self.is_active.store(service.connect(), Relaxed);
                engine.has_work().then(|| self.tick(&mut engine, &mut service))
            });
            let message = match wait {
                Some(Some(wait)) => self.inbox.recv_timeout(wait),
                idle => {
                    if idle.is_none() {
                        service.manager = None;
                        self.is_active.store(false, Relaxed);
                    }
                    self.inbox.recv().map_err(|_| RecvTimeoutError::Disconnected)
                }
            };
            // Handles everything that has arrived before looking at the players again.
            let mut next = match message {
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Ok(message) => Some(message),
            };
            while let Some(message) = next {
                match message {
                    Message::Configure(settings) => engine.configure(settings),
                    Message::Track(track) => engine.set_track(track),
                    Message::Segments(video_id, segments) => engine.set_segments(video_id, segments),
                    Message::Loop(mode) => engine.set_loop(mode),
                    Message::Sleep(until_ms) => engine.set_sleep(until_ms),
                    Message::Quit => return Ok(()),
                }
                next = self.inbox.try_recv().ok();
            }
        }
    }

    fn tick(&self, engine: &mut MediaEngine, service: &mut Service) -> Duration {
        let mut live = service.players(|app| engine.handles(app));
        let states: Vec<PlayerState> = live.0.iter().map(|(state, _)| state.clone()).collect();
        let now = Now { since_boot_ms: since_boot_ms(), epoch_ms: epoch_ms() };
        let (wait, events) = engine.tick(&states, now, &mut live);
        events.into_iter().for_each(|event| self.report(event));
        Duration::from_millis(wait)
    }

    fn report(&self, event: EngineEvent) {
        debug!("media event {event:?}");
        match event {
            EngineEvent::Skipped { saved_ms, .. } => {
                self.state.stats.segments_skipped.fetch_add(1, Relaxed);
                self.state.stats.time_saved_ms.fetch_add(saved_ms, Relaxed);
            }
            EngineEvent::SleepTriggered => drop(self.state.set_sleep_timer(0)),
            EngineEvent::LoopFinished => self.state.set_ab_loop(AbLoopStatus::default()),
            EngineEvent::Listened(listen) => {
                let state = Arc::clone(&self.state);
                self.runtime.spawn(async move {
                    state.integrations.submit_listen(&state.policy().cfg.integrations, &listen).await;
                });
            }
        }
    }
}

/// The media session service, connected when needed.
struct Service<'a> {
    binder: &'a Binder,
    manager: Option<Remote<'a>>,
    may_list_all_users: bool,
}

impl<'a> Service<'a> {
    fn connect(&mut self) -> bool {
        if !self.manager.as_ref().is_some_and(Remote::is_alive) {
            self.manager = self.binder.session_manager();
        }
        self.manager.is_some()
    }

    /// The players of the apps that `is_wanted` accepts, one for each app.
    fn players(&mut self, is_wanted: impl Fn(&str) -> bool) -> LivePlayers<'a> {
        let Some(manager) = &self.manager else { return LivePlayers::default() };
        let sessions = match manager.sessions(0) {
            Ok(sessions) => sessions,
            Err(_) => {
                self.manager = None;
                return LivePlayers::default();
            }
        };
        let players = LivePlayers::collect(sessions, &is_wanted);
        if !players.0.is_empty() || !self.may_list_all_users || !Session::takes_all_users(self.binder) {
            return players;
        }
        // The app may run in a work profile.
        match manager.sessions(-1) {
            Ok(sessions) => LivePlayers::collect(sessions, &is_wanted),
            Err(e) => {
                self.may_list_all_users = !e.is_refusal();
                players
            }
        }
    }
}

#[derive(Default)]
struct LivePlayers<'a>(Vec<(PlayerState, Session<'a>)>);

impl<'a> LivePlayers<'a> {
    fn collect(sessions: Vec<Session<'a>>, is_wanted: impl Fn(&str) -> bool) -> Self {
        let mut players: Vec<(PlayerState, Session)> = Vec::new();
        for session in sessions {
            let Some(app) = session.package_name().filter(|app| is_wanted(app)) else { continue };
            let reported = session.playback_state();
            let state = PlayerState {
                app,
                playing: reported.is_some_and(|state| state.is_playing()),
                pausable: reported.is_some_and(|state| state.is_pausable()),
                position_ms: reported.map_or(-1, |state| state.position_ms),
                updated_ms: reported.map_or(0, |state| state.updated_ms),
                speed: reported.map_or(1.0, |state| state.speed),
            };
            // An app can keep old sessions around. The one that plays counts.
            match players.iter_mut().find(|(known, _)| known.app == state.app) {
                None => players.push((state, session)),
                Some(known) if (known.0.playing, known.0.pausable) < (state.playing, state.pausable) => {
                    *known = (state, session);
                }
                Some(_) => {}
            }
        }
        Self(players)
    }

    fn session(&self, app: &str) -> Option<&Session<'a>> {
        self.0.iter().find(|(state, _)| state.app == app).map(|(_, session)| session)
    }
}

impl Players for LivePlayers<'_> {
    fn seek(&mut self, app: &str, to_ms: i64) -> bool {
        self.session(app).is_some_and(|session| session.seek(app, to_ms))
    }

    fn pause(&mut self, app: &str) {
        self.session(app).map(|session| session.pause(app));
    }

    fn is_muted(&mut self) -> bool {
        let output = Command::new("cmd").args(["media_session", "volume", "--get"]).output();
        output
            .is_ok_and(|out| out.status.success() && parse_media_volume_is_zero(&String::from_utf8_lossy(&out.stdout)))
    }

    fn live_position(&mut self, app: &str) -> Option<i64> {
        let output = Command::new("dumpsys").args(["-t", "2", "media_session"]).output().ok()?;
        parse_dumped_position(&String::from_utf8_lossy(&output.stdout), app)
    }
}

/// Finds an app's position in the report of the media service.
pub fn parse_dumped_position(dump: &str, app: &str) -> Option<i64> {
    let mut sessions = dump.split("package=").filter(|session| session.lines().next() == Some(app));
    sessions.find_map(|session| {
        let digits = session.split(" position=").nth(1)?.split(',').next()?;
        digits.trim().parse().ok().filter(|&position| position >= 0)
    })
}

pub fn parse_media_volume_is_zero(output: &str) -> bool {
    let output = output.to_ascii_lowercase() + "\n";
    ["volume is 0 ", "volume is 0\n", "current=0", "muted=true"].into_iter().any(|sign| output.contains(sign))
}

#[derive(Debug, Serialize)]
pub struct ProbedSession {
    pkg: String,
    uid: i32,
    state: i32,
    playing: bool,
    position_ms: i64,
    speed: f32,
    update_time_ms: i64,
}

#[derive(Debug, Serialize)]
pub struct MediaProbeReport {
    ok: bool,
    api_level: u32,
    binder_loaded: bool,
    media_session_connected: bool,
    abi: MediaBinderAbi,
    sessions: Vec<ProbedSession>,
    detail: String,
}

/// Lists the media sessions the way the worker sees them, to find out why an option does nothing.
pub fn probe_media_sessions() -> MediaProbeReport {
    let api_level = detect_api_level();
    let abi = resolve_media_binder_abi(api_level);
    let failed = |abi: &MediaBinderAbi, binder_loaded, media_session_connected, detail: String| MediaProbeReport {
        ok: false,
        api_level,
        binder_loaded,
        media_session_connected,
        abi: abi.clone(),
        sessions: Vec::new(),
        detail,
    };
    let binder = match Binder::load(abi.clone()) {
        Ok(binder) => binder,
        Err(e) => return failed(&abi, false, false, e),
    };
    let Some(manager) = binder.session_manager() else {
        return failed(&abi, true, false, "media_session service unavailable".into());
    };
    let sessions = match manager.sessions(0) {
        Ok(sessions) if sessions.is_empty() && abi.get_sessions.takes_int => manager.sessions(-1).unwrap_or(sessions),
        Ok(sessions) => sessions,
        Err(e) => return failed(&abi, true, true, e.message),
    };
    let describe = |session: Session| {
        let state = session.playback_state();
        ProbedSession {
            pkg: session.package_name().unwrap_or_default(),
            uid: session.uid,
            state: state.map_or(0, |state| state.state),
            playing: state.is_some_and(|state| state.is_playing()),
            position_ms: state.map_or(-1, |state| state.position_ms),
            speed: state.map_or(1.0, |state| state.speed),
            update_time_ms: state.map_or(0, |state| state.updated_ms),
        }
    };
    MediaProbeReport {
        ok: true,
        detail: "native libbinder_ndk connected".into(),
        sessions: sessions.into_iter().map(describe).collect(),
        ..failed(&abi, true, true, String::new())
    }
}
