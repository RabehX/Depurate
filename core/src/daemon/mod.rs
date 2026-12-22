//! The background service. It starts every part, watches over them, and puts the network back when it ends.

pub mod routing;
pub mod state;
pub mod status;

use std::fs;
use std::sync::Arc;
use std::time::Duration;

use tokio::signal::unix::{signal, SignalKind};
use tokio::task::JoinSet;

use crate::apps::detect_api_level;
use crate::ca::init_ca;
use crate::config::{pid_path, socket_path, Config};
use crate::ebpf::detach_leftovers;
use crate::files::save_private;
use crate::http_client::{install_crypto_provider, SharedHttpClient};
use crate::ipc::{bind_ipc_listener, run_ipc_server};
use crate::net::{detect_net_backend, PROXY_PORT};
use crate::ns_mount::prepare_ca_stage;
use crate::proxy::{bind_loopback_listeners, Proxy};
use crate::rules::Rules;
use crate::watcher::{module_turned_off, watch_app_starts, watch_packages_and_network};

pub use state::{DaemonState, Host};
pub use status::{offline_status, AbLoopStatus, VERSION};

/// Filtering, attaching apps and commands run here, away from the thread that moves the data.
const WORKER_THREADS: usize = 4;

pub fn run_daemon() -> Result<(), String> {
    install_crypto_provider();
    let ca = init_ca(false)?;
    let api_level = detect_api_level();
    if let Err(e) = prepare_ca_stage(api_level) {
        eprintln!("[depurate] prepare_ca_stage: {e}");
    }
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    let runtime = runtime.enable_all().max_blocking_threads(WORKER_THREADS).build();
    runtime.map_err(|e| format!("start runtime: {e}"))?.block_on(serve(api_level, ca.hash))
}

async fn serve(api_level: u32, ca_hash: String) -> Result<(), String> {
    // The program is in the module's `bin` folder.
    let program = std::env::current_exe().map_err(|e| format!("find the module's folder: {e}"))?;
    let module = program.ancestors().nth(2).unwrap_or(&program);
    let (listeners, listen_addr, has_ipv6) = bind_loopback_listeners(PROXY_PORT)?;
    let ipc = bind_ipc_listener()?;
    save_private(&pid_path(), format!("{}\n", std::process::id()).as_bytes())?;

    // A daemon that was killed may have left its redirects behind.
    detach_leftovers();

    let host = Host { api_level, ca_hash, listen_addr, has_ipv6, net_backend: detect_net_backend() };
    debug!("daemon v{VERSION} starts on {host:?}");
    let (cfg, rules) = (Config::load(), Rules::load());
    let state = Arc::new(DaemonState::new(cfg.clone(), rules.clone(), SharedHttpClient::new(), host));

    let mut parts = JoinSet::new();
    let proxy = Proxy::new(Arc::clone(&state))?;
    for listener in listeners {
        parts.spawn(proxy.clone().accept(listener));
    }
    parts.spawn(run_ipc_server(ipc, Arc::clone(&state)));
    state.media.start_worker(&state)?;
    // The proxy already answers, so routing the apps to it now loses no connection.
    state.apply(cfg, rules);
    state.attach_apps().await;
    parts.spawn(watch_app_starts(Arc::clone(&state)));
    parts.spawn(watch_packages_and_network(Arc::clone(&state)));
    parts.spawn(update_rules_daily(Arc::clone(&state)));

    let mut terminate = signal(SignalKind::terminate()).map_err(|e| format!("listen for SIGTERM: {e}"))?;
    let result = tokio::select! {
        _ = tokio::signal::ctrl_c() => Ok(()),
        _ = terminate.recv() => Ok(()),
        () = module_turned_off(module) => Ok(()),
        result = state.stopped() => result,
        // None of the parts ends by itself, so without this one the daemon would only look alive.
        Some(ended) = parts.join_next() => Err(match ended {
            Ok(()) => "a part of the daemon ended".to_owned(),
            Err(e) => format!("a part of the daemon crashed: {e}"),
        }),
    };

    state.stop();
    state.media.quit();
    state.routing.detach();
    parts.abort_all();
    for file in [socket_path(), pid_path()] {
        let _ = fs::remove_file(file);
    }
    result
}

async fn update_rules_daily(state: Arc<DaemonState>) {
    let mut failures = 0;
    loop {
        let cfg = &state.policy().cfg.integrations;
        if cfg.rules_auto_update && Rules::is_cache_stale() {
            match Rules::refresh_from_remote(&state.http, &cfg.rules_url).await {
                Ok(rules) => {
                    failures = 0;
                    eprintln!("[depurate] updated the filter rules to v{}", rules.version);
                    let state = Arc::clone(&state);
                    let _ = tokio::task::spawn_blocking(move || state.reload()).await;
                }
                Err(e) => {
                    failures += 1;
                    eprintln!("[depurate] updating the filter rules failed: {e}");
                }
            }
        }
        tokio::time::sleep(until_next_update(failures)).await;
    }
}

/// The phone is often offline when the daemon starts, so a failed update is tried again after a minute. Each further
/// failure doubles the wait.
pub fn until_next_update(failures: u32) -> Duration {
    const DAY: Duration = Duration::from_secs(24 * 3600);
    match failures {
        0 => DAY,
        _ => DAY.min(Duration::from_secs(60) * 2u32.saturating_pow(failures - 1)),
    }
}
