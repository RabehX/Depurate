//! Sends the apps' traffic to the proxy: with eBPF where the kernel allows it, otherwise with firewall rules.

use std::net::SocketAddr;
use std::sync::Mutex;

use crate::ebpf::EbpfManager;
use crate::net::{apply_rules, cleanup_rules, rules_intact, PROXY_PORT};
use crate::sync::lock;

pub struct Routing {
    ebpf: Mutex<Option<EbpfManager>>,
    backend: Mutex<&'static str>,
    /// The proxy could also listen on IPv6.
    has_ipv6: bool,
}

impl Routing {
    pub fn new(has_ipv6: bool, backend: &'static str) -> Self {
        Self { ebpf: Mutex::new(None), backend: Mutex::new(backend), has_ipv6 }
    }

    pub fn backend(&self) -> &'static str {
        *lock(&self.backend)
    }

    /// Redirects the traffic of `uids` and returns what does it.
    pub fn apply(&self, uids: &[u32], ipv6: bool) -> Result<&'static str, String> {
        let result = self.redirect(uids, ipv6 && self.has_ipv6);
        *lock(&self.backend) = result.as_ref().map_or("none", |backend| backend);
        result
    }

    fn redirect(&self, uids: &[u32], ipv6: bool) -> Result<&'static str, String> {
        let forced = std::env::var("DEPURATE_FORCE_NET_BACKEND").unwrap_or_default();
        let forced = Some(forced.trim()).filter(|name| !name.is_empty() && *name != "auto");
        let backend = match forced {
            None => match self.apply_ebpf(uids, ipv6) {
                Ok(()) => "ebpf",
                Err(e) => {
                    eprintln!("[depurate] eBPF unavailable ({e}); using nft/iptables fallback");
                    apply_rules(uids, PROXY_PORT, ipv6, None)?
                }
            },
            Some("ebpf") => {
                self.apply_ebpf(uids, ipv6).map_err(|e| format!("forced eBPF unavailable: {e}"))?;
                "ebpf"
            }
            Some(_) => {
                *lock(&self.ebpf) = None;
                apply_rules(uids, PROXY_PORT, ipv6, forced)?
            }
        };
        debug!("routing with {backend}: uids={uids:?} ipv6={ipv6} forced={forced:?}");
        Ok(backend)
    }

    fn apply_ebpf(&self, uids: &[u32], ipv6: bool) -> Result<(), String> {
        let mut active = lock(&self.ebpf);
        if active.as_mut().is_some_and(|ebpf| ebpf.redirects_ipv6() == ipv6 && ebpf.sync_uids(uids).is_ok()) {
            return Ok(());
        }
        // The old programs have to go before new ones are attached.
        *active = None;
        let ebpf = EbpfManager::attach(uids, PROXY_PORT, ipv6)?;
        eprintln!("[depurate] eBPF active on {ebpf}");
        *active = Some(ebpf);
        drop(active);
        cleanup_rules();
        Ok(())
    }

    pub fn is_intact(&self, uids: &[u32], ipv6: bool) -> bool {
        match self.backend() {
            "ebpf" => lock(&self.ebpf).is_some(),
            backend => rules_intact(backend, ipv6 && self.has_ipv6, uids),
        }
    }

    /// Lets all traffic go directly to the internet again.
    pub fn detach(&self) {
        *lock(&self.ebpf) = None;
        cleanup_rules();
    }

    /// Where a connection redirected by eBPF was going.
    pub fn original_destination(&self, peer: SocketAddr) -> Option<SocketAddr> {
        lock(&self.ebpf).as_ref()?.take_target(peer)
    }
}
