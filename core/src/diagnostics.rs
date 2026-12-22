//! Checks the user can run to see that everything is private and working.

use std::collections::BTreeSet;
use std::net::{IpAddr, ToSocketAddrs};

use serde::Serialize;

use crate::apps::{detect_api_level, enabled_uids, running_pids};
use crate::ca::{check_ca_permissions, read_ca_hash, system_stores_untouched};
use crate::config::Config;
use crate::net::active_redirects;
use crate::ns_mount::{ca_stage_ready, is_pid_ca_attached};
use crate::rules::Rules;

#[derive(Debug, Clone, Serialize)]
pub struct StealthCheck {
    pub id: &'static str,
    pub label: &'static str,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct StealthReport {
    pub ok: bool,
    pub api_level: u32,
    pub checks: Vec<StealthCheck>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DnsCheckReport {
    pub ok: bool,
    pub host: String,
    pub ips: Vec<String>,
    pub blocked: bool,
    pub detail: String,
}

/// Checks that another ad blocker does not stop the watch history from being saved.
pub fn check_watch_history_dns() -> DnsCheckReport {
    const HOST: &str = "s.youtube.com";
    let found = (HOST, 443).to_socket_addrs().map(|addrs| addrs.map(|addr| addr.ip()).collect::<Vec<_>>());
    classify_dns_ips(HOST, &found.unwrap_or_default())
}

pub fn classify_dns_ips(host: &str, ips: &[IpAddr]) -> DnsCheckReport {
    let unique: BTreeSet<&IpAddr> = ips.iter().collect();
    let is_sinkhole = unique.iter().any(|ip| ip.is_unspecified() || ip.is_loopback());
    let ips: Vec<String> = unique.iter().map(ToString::to_string).collect();
    let list = ips.join(", ");
    let detail = if ips.is_empty() {
        format!("{host} failed to resolve (watch history may not save)")
    } else if is_sinkhole {
        format!("{host} resolved to a local/sinkhole address ({list}); whitelist it in your ad blocker to keep watch history working")
    } else {
        format!("{host} resolved normally ({list})")
    };
    let blocked = ips.is_empty() || is_sinkhole;
    DnsCheckReport { ok: !blocked, host: host.to_owned(), ips, blocked, detail }
}

pub fn verify_stealth(cfg: &Config, rules: &Rules, live_backend: Option<&str>) -> StealthReport {
    let api_level = detect_api_level();
    let hash = read_ca_hash().unwrap_or_default();
    let checks = vec![
        check_certificate(&hash),
        check_system_stores(&hash),
        check_app_isolation(cfg, api_level, &hash),
        check_routing(live_backend),
        check_addresses(cfg, rules),
    ];
    StealthReport { ok: checks.iter().all(|check| check.ok), api_level, checks }
}

fn check_certificate(hash: &str) -> StealthCheck {
    let (private, permissions) = check_ca_permissions();
    let staged = ca_stage_ready(hash);
    let detail = if hash.is_empty() {
        "Local certificate not initialized yet".into()
    } else if !staged {
        format!("Certificate {hash} ready; stage initializes when active")
    } else if !private {
        format!("Key permissions issue: {permissions}")
    } else {
        format!("Unique certificate {hash} staged ({permissions})")
    };
    StealthCheck { id: "ca_stage", label: "Certificate Store", ok: staged && private, detail }
}

fn check_system_stores(hash: &str) -> StealthCheck {
    let ok = system_stores_untouched(hash);
    let detail = match ok {
        true => "Global system certificate folders are completely untouched",
        false => "Legacy global certificate mount still present (reboot to clear)",
    };
    StealthCheck { id: "global_clean", label: "System Store Untouched", ok, detail: detail.into() }
}

fn check_app_isolation(cfg: &Config, api_level: u32, hash: &str) -> StealthCheck {
    let pids = running_pids(&enabled_uids(cfg));
    let attached = pids.iter().filter(|&&pid| is_pid_ca_attached(pid, api_level, hash)).count();
    let (ok, detail) = if pids.is_empty() {
        (ca_stage_ready(hash), "Ready for automatic per-app isolation on next app launch".into())
    } else {
        (attached == pids.len(), format!("Isolated inside {attached}/{} active target process(es)", pids.len()))
    };
    StealthCheck { id: "per_pid_ns", label: "Per-App Isolation", ok, detail }
}

fn check_routing(live_backend: Option<&str>) -> StealthCheck {
    let (ok, detail) = match active_redirects() {
        (None, None) if live_backend == Some("ebpf") => {
            (true, "Kernel eBPF cgroup/sock_addr active (zero iptables/nft rules)".into())
        }
        (None, None) => (true, "No active firewall rules (paused, offline, or eBPF direct routing)".into()),
        _ if live_backend == Some("ebpf") => (false, "eBPF active but legacy iptables/nft rules still present".into()),
        (Some(iptables), _) => {
            let rules: Vec<&str> = iptables.lines().filter(|line| line.starts_with("-A ")).collect();
            match rules.iter().all(|rule| rule.contains("--uid-owner")) {
                true => (true, format!("Active routing restricted to {} target app UID(s)", rules.len())),
                false => (false, "Found routing rule missing app UID limit".into()),
            }
        }
        (None, Some(nft)) if nft.contains("skuid") => (true, "Active routing restricted to target app UIDs".into()),
        (None, Some(_)) => (false, "Routing table missing app UID filter".into()),
    };
    StealthCheck { id: "uid_scope", label: "App-Only Routing", ok, detail }
}

pub fn check_addresses(cfg: &Config, rules: &Rules) -> StealthCheck {
    let ghost_hosts = rules.ghost_hosts.iter().filter(|_| cfg.privacy.ghost_mode);
    let mut hosts = rules.intercept_hosts.iter().chain(ghost_hosts);
    let is_youtube = |host: &String| host == "youtubei.googleapis.com" || host.ends_with(".youtube.com");
    StealthCheck {
        id: "sni_passthrough",
        label: "YouTube Addresses Only",
        ok: !rules.intercept_hosts.is_empty() && hosts.all(is_youtube),
        detail: "Only requests to YouTube and its video servers (googlevideo.com) are read".into(),
    }
}
