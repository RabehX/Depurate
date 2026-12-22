//! Keeps everything in place while apps start and update, and while the network changes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::time::{interval, sleep, Instant, Interval, MissedTickBehavior};

use crate::apps::enabled_uids;
use crate::daemon::DaemonState;
use crate::kernel_events::{FolderEvent, FolderEvents, NetworkEvents, CHANGED_FILES, NEW_FILES};
use crate::rro::{apply_theme, is_rro_supported, is_theme_intact};
use crate::sockets::destroy_target_sockets;

const PACKAGES_FOLDER: &str = "/data/system";
const PACKAGES_FILE: &str = "packages.list";

/// Returns once the root manager has turned the module off or marked it for removal. A soft reboot leaves the daemon
/// running and skips the scripts of a module that is off, so nothing else would stop it.
pub async fn module_turned_off(module: &Path) {
    let events = FolderEvents::new().ok().filter(|events| events.watch(module, NEW_FILES).is_ok());
    while !["disable", "remove"].iter().any(|flag| module.join(flag).exists()) {
        let was_told = match &events {
            Some(events) => events.next().await.is_ok(),
            None => false,
        };
        if !was_told {
            sleep(Duration::from_secs(30)).await;
        }
    }
}

/// Gives newly started apps the certificate. Android puts each process in its app's cgroup folder.
pub async fn watch_app_starts(state: Arc<DaemonState>) {
    let mut folders = AppFolders::new();
    // The proxy also attaches apps when they connect, so this only catches what both missed.
    let mut safety_check = every(Duration::from_secs(if folders.is_some() { 180 } else { 5 }));
    loop {
        if let Some(folders) = &mut folders {
            folders.follow(&state.active_uids());
        }
        state.attach_apps().await;
        let app_started = async {
            match &folders {
                Some(folders) => folders.app_started(&state.active_uids()).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = state.uids_changed.notified() => {}
            () = app_started => {}
            _ = safety_check.tick() => {}
        }
    }
}

/// The cgroup folders in which processes of the filtered apps appear.
struct AppFolders {
    events: FolderEvents,
    root: PathBuf,
    root_watch: i32,
    watches: HashMap<u32, i32>,
}

impl AppFolders {
    fn new() -> Option<Self> {
        let root = [Path::new("/sys/fs/cgroup/apps"), Path::new("/sys/fs/cgroup")]
            .into_iter()
            .find(|folder| folder.join("cgroup.controllers").is_file())?;
        let events = FolderEvents::new().ok()?;
        let root_watch = events.watch(root, NEW_FILES).ok()?;
        Some(Self { events, root: root.to_owned(), root_watch, watches: HashMap::new() })
    }

    /// Watches the folders of exactly these apps. An app that never ran has no folder yet.
    fn follow(&mut self, uids: &[u32]) {
        self.watches.retain(|uid, watch| {
            let is_wanted = uids.contains(uid);
            if !is_wanted {
                self.events.unwatch(*watch);
            }
            is_wanted
        });
        for uid in uids {
            // Android removes the folder with the app's last process. Watching it again is harmless.
            if let Ok(watch) = self.events.watch(&self.root.join(format!("uid_{uid}")), NEW_FILES) {
                self.watches.insert(*uid, watch);
            }
        }
    }

    async fn app_started(&self, uids: &[u32]) {
        let is_ours = |event: &FolderEvent| {
            let uid = || event.name.as_deref()?.strip_prefix("uid_")?.parse().ok();
            match event.watch == self.root_watch {
                true => uid().is_some_and(|uid| uids.contains(&uid)),
                false => self.watches.values().any(|&watch| watch == event.watch),
            }
        };
        loop {
            match self.events.next().await {
                Ok(events) if events.iter().any(is_ours) => return,
                Ok(_) => {}
                Err(_) => sleep(Duration::from_secs(2)).await,
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    /// An app was installed, updated or removed.
    Packages,
    Network,
    /// Nothing is known to have changed, but it is time to look.
    Time,
}

/// Repairs the redirects when Android resets them, and the theme after app updates.
pub async fn watch_packages_and_network(state: Arc<DaemonState>) {
    let mut changes = Changes::new();
    let mut checked = Instant::now();
    let mut theme_checked = Instant::now();
    let theme_interval = Duration::from_secs(if changes.packages.is_some() { 600 } else { 60 });
    loop {
        let change = changes.next().await;
        // Nothing but this daemon can remove eBPF programs, so regular checks can be rare.
        let is_stable = state.routing.backend() == "ebpf" && changes.packages.is_some();
        let is_recent = is_stable && checked.elapsed() < Duration::from_secs(300);
        if state.is_paused() || (change == Change::Time && is_recent) {
            continue;
        }
        checked = Instant::now();
        let is_theme_due = change == Change::Packages || theme_checked.elapsed() >= theme_interval;
        if is_theme_due {
            theme_checked = checked;
        }
        let state = Arc::clone(&state);
        let check = move || {
            check_routing(&state, change);
            if is_theme_due {
                check_theme(&state);
            }
        };
        // This starts other programs, and the proxy must not wait for them.
        if let Err(e) = tokio::task::spawn_blocking(check).await {
            eprintln!("[depurate] checking the redirects failed: {e}");
        }
    }
}

struct Changes {
    packages: Option<FolderEvents>,
    network: Option<NetworkEvents>,
    timer: Interval,
    /// Android may still be setting up a new network when it is first reported.
    second_look: Option<Instant>,
}

impl Changes {
    fn new() -> Self {
        let packages = FolderEvents::new().ok();
        let packages = packages.filter(|events| events.watch(Path::new(PACKAGES_FOLDER), CHANGED_FILES).is_ok());
        let network = NetworkEvents::new().ok();
        debug!("watching packages={} network={}", packages.is_some(), network.is_some());
        Self { packages, network, timer: every(Duration::from_secs(30)), second_look: None }
    }

    async fn next(&mut self) -> Change {
        let packages_changed = async {
            let Some(events) = &self.packages else { return std::future::pending().await };
            loop {
                match events.next().await {
                    Ok(events) if events.iter().any(|event| event.name.as_deref() == Some(PACKAGES_FILE)) => return,
                    Ok(_) => {}
                    Err(_) => sleep(Duration::from_secs(5)).await,
                }
            }
        };
        let network_changed = async {
            let Some(events) = &self.network else { return std::future::pending().await };
            while events.changed().await.is_err() {
                sleep(Duration::from_secs(2)).await;
            }
        };
        let second_look = async {
            match self.second_look {
                Some(time) => tokio::time::sleep_until(time).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = packages_changed => Change::Packages,
            () = network_changed => {
                self.second_look = Some(Instant::now() + Duration::from_millis(600));
                Change::Network
            }
            () = second_look => {
                self.second_look = None;
                Change::Network
            }
            _ = self.timer.tick() => Change::Time,
        }
    }
}

fn check_routing(state: &DaemonState, change: Change) {
    let cfg = &state.policy().cfg;
    let uids = enabled_uids(cfg);
    let is_intact = uids.is_empty() || state.routing.is_intact(&uids, cfg.stealth.dual_stack_ipv6);
    if !is_intact || *state.active_uids() != uids {
        match state.route(true) {
            Ok(backend) => eprintln!("[depurate] restored the redirects ({backend}, {change:?}, intact={is_intact})"),
            Err(e) => eprintln!("[depurate] restoring the redirects failed: {e}"),
        }
    } else if change == Change::Network && state.routing.backend() != "ebpf" {
        // Connections opened while the network was changing may have gone past the firewall rules.
        destroy_target_sockets(&uids);
    }
}

fn check_theme(state: &DaemonState) {
    let cfg = &state.policy().cfg;
    if !is_rro_supported(state.host.api_level) || is_theme_intact(cfg) {
        return;
    }
    let result = apply_theme(cfg);
    if result.ok && result.overlays_applied > 0 {
        eprintln!("[depurate] applied {} theme overlay(s) again", result.overlays_applied);
    }
}

fn every(period: Duration) -> Interval {
    let mut timer = interval(period);
    timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
    timer.reset();
    timer
}
