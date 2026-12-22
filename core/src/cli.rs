//! The commands of `depurate-ctl`. The app's scripts and its WebUI use them too.

use std::fs;
use std::future::Future;
use std::io::Read;

use serde::Serialize;
use serde_json::{json, Value};

use crate::apps::detect_api_level;
use crate::ca::init_ca;
use crate::channel_list::{ChannelList, ListKind, AISLIST, AI_ARTISTS};
use crate::config::Config;
use crate::daemon::{offline_status, run_daemon, VERSION};
use crate::daily::DailyTracker;
use crate::diagnostics::{check_watch_history_dns, verify_stealth};
use crate::ebpf::{detach_leftovers, probe_ebpf};
use crate::http_client::{install_crypto_provider, SharedHttpClient};
use crate::ipc::{send_ipc, IpcRequest};
use crate::media::probe_media_sessions;
use crate::net::cleanup_rules;
use crate::ns_mount::{attach_ca_to_pid, prepare_ca_stage};
use crate::rro::{apply_theme, clear_depurate_overlays};
use crate::rules::Rules;

const USAGE: &str = "Usage:
  depurate-ctl init-ca [--force] [--json]
  depurate-ctl attach-ca <pid>
  depurate-ctl media-probe
  depurate-ctl ebpf-check
  depurate-ctl dns-check
  depurate-ctl daemon
  depurate-ctl net-cleanup
  depurate-ctl status [--json]
  depurate-ctl config get [dot.path] | set <dot.path> <json_val> | export | import <file|-> | reset
  depurate-ctl mode <normal|focus|radio>
  depurate-ctl pause | resume
  depurate-ctl theme apply | clear
  depurate-ctl stealth verify [--json]
  depurate-ctl rules get | update [url]
  depurate-ctl sleep-timer <minutes>
  depurate-ctl ab-loop <a_ms> <b_ms> | video | off
  depurate-ctl daily-reset
  depurate-ctl aislist update | status
  depurate-ctl ai-artists update | status
  depurate-ctl report";

pub fn run_cli(args: &[String]) -> Result<(), String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let wants_json = args.contains(&"--json");
    match args[..] {
        [] | ["help" | "--help" | "-h", ..] => println!("depurate-ctl {VERSION}\n{USAGE}"),
        ["version" | "--version" | "-V", ..] => println!("depurate-ctl {VERSION}"),
        ["daemon", ..] => return run_daemon(),
        ["init-ca", ..] => init_certificate(args.contains(&"--force") || args.contains(&"-f"), wants_json)?,
        ["attach-ca", pid, ..] => attach_ca_to_pid(pid.parse().map_err(|_| "invalid pid")?).map(drop)?,
        ["net-cleanup", ..] => clean_up_network(),
        ["media-probe", ..] => print(&probe_media_sessions()),
        ["ebpf-check", ..] => print(&probe_ebpf()),
        ["dns-check", ..] => print(&check_watch_history_dns()),
        ["status", ..] => show_status(wants_json),
        ["report", ..] => show_report(),
        ["stealth", "verify", ..] => show_privacy_check(wants_json),
        ["config", ref command @ ..] => configure(command)?,
        ["mode", mode, ..] => {
            Config::update(|cfg| cfg.apply_mode(mode))?;
            print(&json!({ "ok": true, "mode": mode, "reloaded": tell_daemon(&IpcRequest::Reload) }));
        }
        ["pause", ..] => set_enabled(false)?,
        ["resume", ..] => set_enabled(true)?,
        ["theme", "apply", ..] => print(&apply_theme(&Config::load())),
        ["theme", "clear", ..] => clear_theme()?,
        ["rules", "get", ..] => print(&Rules::load()),
        ["rules", "update", ref url @ ..] => update_rules(url.first().copied())?,
        ["aislist", action, ..] => channel_list(&AISLIST, action)?,
        ["ai-artists", action, ..] => channel_list(&AI_ARTISTS, action)?,
        ["sleep-timer", minutes, ..] => {
            let minutes = minutes.parse().map_err(|_| "invalid minutes")?;
            print(&send_ipc(&IpcRequest::SleepTimer { minutes })?);
        }
        ["ab-loop", ref points @ ..] => print(&send_ipc(&loop_request(points)?)?),
        ["daily-reset", ..] => {
            let reloaded = tell_daemon(&IpcRequest::DailyReset);
            if !reloaded {
                DailyTracker::load().reset_today()?;
            }
            print(&json!({ "ok": true, "daily_videos_today": 0, "reloaded": reloaded }));
        }
        [command, ..] => return Err(format!("unknown or incomplete command: {command} (run `depurate-ctl help`)")),
    }
    Ok(())
}

fn print(value: &impl Serialize) {
    println!("{}", json!(value));
}

/// Sends a command to the daemon if it is running, and says whether it was.
fn tell_daemon(request: &IpcRequest) -> bool {
    send_ipc(request).is_ok()
}

/// Runs a download without a daemon.
fn download<T>(work: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
    runtime.map_err(|e| format!("start runtime: {e}"))?.block_on(work)
}

fn new_http_client() -> SharedHttpClient {
    install_crypto_provider();
    SharedHttpClient::new()
}

fn init_certificate(force: bool, wants_json: bool) -> Result<(), String> {
    let info = init_ca(force)?;
    if let Err(e) = prepare_ca_stage(detect_api_level()) {
        eprintln!("[depurate] {e}");
    }
    if wants_json {
        print(&json!({
            "ok": true,
            "hash": info.hash,
            "ca_cert": info.ca_cert_path,
            "ca_hashed": info.ca_hashed_path,
            "leaf_cert": info.leaf_cert_path,
            "leaf_key": info.leaf_key_path,
        }));
    } else {
        println!("ca_hash={}\nca_file={}", info.hash, info.ca_hashed_path.display());
    }
    Ok(())
}

/// Removes redirects left by a daemon that was killed, so the apps are not cut off until it is back.
fn clean_up_network() {
    detach_leftovers();
    cleanup_rules();
}

fn current_status() -> Value {
    send_ipc(&IpcRequest::Status).unwrap_or_else(|_| json!(offline_status(&Config::load())))
}

fn show_status(wants_json: bool) {
    let status = current_status();
    if wants_json {
        return print(&status);
    }
    let (text, stats) = (|key: &str| status[key].as_str().unwrap_or("unknown"), &status["stats"]);
    println!("Depurate v{VERSION} | state={} | mode={}", text("state"), text("mode"));
    if status["running"] == true {
        println!("pid={} | rss={} KB | uptime={}s", status["pid"], status["rss_kb"], status["uptime_s"]);
    }
    println!(
        "ca={} (mounted={}) | ads={} | shorts={} | sb_skips={}",
        text("ca_mode"),
        status["ca_mounted"],
        stats["ads_blocked"],
        stats["shorts_filtered"],
        stats["segments_skipped"],
    );
}

fn live_backend() -> Option<String> {
    Some(send_ipc(&IpcRequest::Status).ok()?["net_backend"].as_str()?.to_owned())
}

fn show_privacy_check(wants_json: bool) {
    let report = verify_stealth(&Config::load(), &Rules::load(), live_backend().as_deref());
    if wants_json {
        return print(&report);
    }
    let result = if report.ok { "PASS" } else { "ATTENTION" };
    println!("Depurate Stealth Audit (API {}) : {result}", report.api_level);
    for check in &report.checks {
        println!("[{}] {}: {}", if check.ok { "OK" } else { "FAIL" }, check.label, check.detail);
    }
}

/// Everything needed to look into a problem, without account keys or personal lists.
fn show_report() {
    let (mut cfg, rules) = (Config::load(), Rules::load());
    let stealth = verify_stealth(&cfg, &rules, live_backend().as_deref());
    cfg.redact();
    print(&json!({
        "depurate_version": VERSION,
        "api_level": detect_api_level(),
        "status": current_status(),
        "stealth": stealth,
        "rules_version": rules.version,
        "config": cfg,
    }));
}

fn configure(command: &[&str]) -> Result<(), String> {
    match command {
        ["get"] => print(&Config::load()),
        ["get", path, ..] => print(&Config::load().get_dot_path(path)?),
        ["export", ..] => println!("{}", Config::load().export_json()?),
        ["set", path, value, ..] => {
            let value = Config::update(|cfg| cfg.set_dot_path(path, value))?;
            let reloaded = tell_daemon(&IpcRequest::Reload);
            print(&json!({ "ok": true, "path": path, "value": value, "reloaded": reloaded }));
        }
        ["import", source @ ..] => {
            let raw = match source.first() {
                None | Some(&"-") => {
                    let mut raw = String::new();
                    std::io::stdin().read_to_string(&mut raw).map_err(|e| format!("read stdin: {e}"))?;
                    raw
                }
                Some(path) => fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?,
            };
            replace_config(|cfg| Config::from_import(&raw, cfg))?;
        }
        ["reset", ..] => replace_config(|_| Ok(Config::default()))?,
        _ => return Err("usage: depurate-ctl config <get|set|export|import|reset>".into()),
    }
    Ok(())
}

fn replace_config(new: impl FnOnce(&Config) -> Result<Config, String>) -> Result<(), String> {
    Config::update(|cfg| {
        *cfg = new(cfg)?;
        Ok(())
    })?;
    print(&json!({ "ok": true, "reloaded": tell_daemon(&IpcRequest::Reload) }));
    Ok(())
}

fn set_enabled(enabled: bool) -> Result<(), String> {
    Config::update(|cfg| {
        cfg.enabled = enabled;
        Ok(())
    })?;
    let notified = tell_daemon(&IpcRequest::Reload);
    if !enabled && !notified {
        clean_up_network();
    }
    let state = if enabled { "active" } else { "paused" };
    print(&json!({ "ok": true, "state": state, "notified_daemon": notified }));
    Ok(())
}

fn clear_theme() -> Result<(), String> {
    let cleared = clear_depurate_overlays();
    Config::update(|cfg| {
        cfg.theme.mode = "stock".into();
        Ok(())
    })?;
    tell_daemon(&IpcRequest::Reload);
    print(&json!({ "ok": true, "mode": "stock", "overlays_cleared": cleared }));
    Ok(())
}

fn update_rules(url: Option<&str>) -> Result<(), String> {
    let saved_url = Config::load().integrations.rules_url;
    let url = url.filter(|url| !url.is_empty()).unwrap_or(&saved_url);
    let rules = download(Rules::refresh_from_remote(&new_http_client(), url))?;
    print(&json!({
        "ok": true,
        "version": rules.version,
        "ad_markers": rules.feed.ad_markers.len(),
        "reloaded": tell_daemon(&IpcRequest::Reload),
    }));
    Ok(())
}

fn channel_list(kind: &'static ListKind, action: &str) -> Result<(), String> {
    let list = ChannelList::load(kind);
    match action {
        "status" => print(&json!({ "ok": true, "entries": list.len(), "stale": list.is_stale() })),
        "update" => {
            let entries = download(list.download(&new_http_client(), &Config::load()))?;
            print(&json!({ "ok": true, "entries": entries, "reloaded": tell_daemon(&IpcRequest::ReloadLists) }));
        }
        _ => return Err(format!("usage: depurate-ctl {} <update|status>", kind.name)),
    }
    Ok(())
}

fn loop_request(points: &[&str]) -> Result<IpcRequest, String> {
    let request = |mode: &str, a_ms, b_ms| IpcRequest::AbLoop { mode: mode.into(), a_ms, b_ms };
    match points {
        ["off" | "0"] => Ok(request("off", 0, 0)),
        ["video", ..] => Ok(request("video", 0, 0)),
        [a, b, ..] => match (a.parse(), b.parse()) {
            (Ok(a_ms), Ok(b_ms)) => Ok(request("ab", a_ms, b_ms)),
            _ => Err(format!("invalid times: {a} {b}")),
        },
        _ => Err("usage: depurate-ctl ab-loop <a_ms> <b_ms> | video | off".into()),
    }
}
