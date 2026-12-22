//! Firewall rules that send the apps' HTTPS traffic to the proxy, for kernels where eBPF is not available.

use std::io::Write;
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

pub const PROXY_PORT: u16 = 8443;
const NFT_TABLE: &[&str] = &["table", "inet", "depurate"];

/// What differs between the IPv4 and IPv6 versions of iptables.
pub struct Family {
    program: &'static str,
    restore: &'static str,
    loopback: &'static str,
    redirect_chain: &'static str,
    reject_chain: &'static str,
}

pub const V4: Family = Family {
    program: "iptables",
    restore: "iptables-restore",
    loopback: "127.0.0.0/8",
    redirect_chain: "DEPURATE_NAT",
    reject_chain: "DEPURATE_OUT",
};

pub const V6: Family = Family {
    program: "ip6tables",
    restore: "ip6tables-restore",
    loopback: "::1/128",
    redirect_chain: "DEPURATE_NAT6",
    reject_chain: "DEPURATE_OUT6",
};

/// Name of the firewall tool that works on this device.
pub fn detect_net_backend() -> &'static str {
    if has_nft() {
        "nft"
    } else if V4.has_table("nat") {
        "iptables"
    } else {
        "none"
    }
}

/// Redirects these apps to the proxy and returns the tool that did it. `forced` names one to use.
pub fn apply_rules(uids: &[u32], port: u16, ipv6: bool, forced: Option<&str>) -> Result<&'static str, String> {
    if uids.is_empty() {
        cleanup_rules();
        return Ok(detect_net_backend());
    }
    let use_nft = match forced {
        Some("nft") => true,
        Some("iptables") => false,
        _ => has_nft(),
    };
    if use_nft {
        match pipe_into("nft", &["-f", "-"], &build_nft_script(uids, port, ipv6)) {
            Ok(()) => {
                cleanup_iptables();
                return Ok("nft");
            }
            Err(e) if forced.is_some() => return Err(e),
            Err(_) => {}
        }
    }
    delete_nft_table();
    apply_iptables(uids, port, ipv6)?;
    Ok("iptables")
}

/// Whether the rules are still in place. Other apps and Android itself may reset them.
pub fn rules_intact(backend: &str, ipv6: bool, uids: &[u32]) -> bool {
    match backend {
        "nft" => {
            let list = |flags: &[&str]| stdout_of("nft", &[flags, &["list"], NFT_TABLE].concat());
            let rules = list(&["-n"]).or_else(|| list(&[]));
            rules.is_some_and(|rules| nft_ruleset_intact(&rules, uids, PROXY_PORT, ipv6))
        }
        "iptables" => {
            V4.chain_intact("nat", V4.redirect_chain, uids)
                && V4.chain_intact("filter", V4.reject_chain, uids)
                && (!has_ip6tables() || V6.chain_intact("filter", V6.reject_chain, uids))
                && (!redirects_ipv6(ipv6) || V6.chain_intact("nat", V6.redirect_chain, uids))
        }
        _ => false,
    }
}

pub fn cleanup_rules() {
    cleanup_iptables();
    delete_nft_table();
}

/// The live redirect rules of either tool, for the privacy check.
pub fn active_redirects() -> (Option<String>, Option<String>) {
    let iptables = V4.run(&["-t", "nat", "-S", V4.redirect_chain]);
    (iptables, stdout_of("nft", &[&["list"], NFT_TABLE].concat()))
}

fn apply_iptables(uids: &[u32], port: u16, ipv6: bool) -> Result<(), String> {
    V4.apply(uids, port, true)?;
    if has_ip6tables() {
        // IPv4 keeps working without this, so a failure here is not fatal.
        let _ = V6.apply(uids, port, redirects_ipv6(ipv6));
    }
    Ok(())
}

fn cleanup_iptables() {
    for family in [V4, V6] {
        for (table, chain) in [("nat", family.redirect_chain), ("filter", family.reject_chain)] {
            // Each older daemon may have left a jump of its own.
            for _ in 0..8 {
                if family.run(&["-t", table, "-D", "OUTPUT", "-j", chain]).is_none() {
                    break;
                }
            }
            family.run(&["-t", table, "-F", chain]);
            family.run(&["-t", table, "-X", chain]);
        }
    }
}

impl Family {
    /// Runs iptables, waiting for its lock where that is supported.
    fn run(&self, args: &[&str]) -> Option<String> {
        stdout_of(self.program, &[&["-w"], args].concat()).or_else(|| stdout_of(self.program, args))
    }

    fn has_table(&self, table: &str) -> bool {
        self.run(&["-t", table, "-L", "OUTPUT", "-n"]).is_some()
    }

    /// Adds the new rules before removing old ones, so traffic never passes unfiltered in between.
    fn apply(&self, uids: &[u32], port: u16, redirect: bool) -> Result<(), String> {
        let script = self.restore_script(uids, port, redirect);
        pipe_into(self.restore, &["-w", "--noflush"], &script)
            .or_else(|_| pipe_into(self.restore, &["--noflush"], &script))
            .or_else(|_| self.run_script(&script))?;
        self.remove_duplicate_jumps("filter", self.reject_chain);
        if redirect {
            self.remove_duplicate_jumps("nat", self.redirect_chain);
        }
        Ok(())
    }

    pub fn restore_script(&self, uids: &[u32], port: u16, redirect: bool) -> String {
        let Self { loopback, redirect_chain, reject_chain, .. } = self;
        let https = |proto: &str, uid: &u32| format!("-p {proto} --dport 443 -m owner --uid-owner {uid}");
        let table = |name: &str, chain: &str, rules: String| {
            format!("*{name}\n:{chain} - [0:0]\n-F {chain}\n{rules}-I OUTPUT 1 -j {chain}\nCOMMIT\n")
        };
        let mut script = String::new();
        if redirect {
            let rule = |uid| {
                let https = https("tcp", uid);
                format!("-A {redirect_chain} ! -d {loopback} {https} -j REDIRECT --to-ports {port}\n")
            };
            script += &table("nat", redirect_chain, uids.iter().map(rule).collect());
        }
        // Without QUIC the apps fall back to HTTPS over TCP, which the proxy can read.
        let mut rejects: String =
            uids.iter().map(|uid| format!("-A {reject_chain} {} -j REJECT\n", https("udp", uid))).collect();
        if !redirect {
            let rule = |uid| format!("-A {reject_chain} ! -d {loopback} {} -j REJECT\n", https("tcp", uid));
            rejects.extend(uids.iter().map(rule));
        }
        script + &table("filter", reject_chain, rejects)
    }

    /// Runs a restore script one command at a time, for devices without a working restore tool.
    fn run_script(&self, script: &str) -> Result<(), String> {
        let mut table = "";
        for line in script.lines().filter(|line| *line != "COMMIT") {
            if let Some(name) = line.strip_prefix('*') {
                table = name;
            } else if let Some(chain) = line.strip_prefix(':') {
                // Fails when the chain is already there, which is fine.
                self.run(&["-t", table, "-N", chain.split(' ').next().unwrap_or(chain)]);
            } else {
                let args: Vec<&str> = ["-t", table].into_iter().chain(line.split(' ')).collect();
                self.run(&args).ok_or_else(|| format!("{} {line} failed", self.program))?;
            }
        }
        Ok(())
    }

    fn remove_duplicate_jumps(&self, table: &str, chain: &str) {
        let rules = self.run(&["-t", table, "-S", "OUTPUT"]).unwrap_or_default();
        let jump = format!("-A OUTPUT -j {chain}");
        let numbered = (1..).zip(rules.lines().map(str::trim).filter(|line| line.starts_with("-A OUTPUT ")));
        let jumps: Vec<usize> = numbered.filter(|(_, rule)| *rule == jump).map(|(number, _)| number).collect();
        for number in jumps.iter().skip(1).rev() {
            self.run(&["-t", table, "-D", "OUTPUT", &number.to_string()]);
        }
    }

    fn chain_intact(&self, table: &str, chain: &str, uids: &[u32]) -> bool {
        let rules = |chain| self.run(&["-t", table, "-S", chain]);
        rules("OUTPUT").is_some_and(|output| iptables_output_has_top_jump(&output, chain))
            && rules(chain).is_some_and(|rules| iptables_chain_has_uids(&rules, uids))
    }
}

/// Whether our chain is the first thing OUTPUT looks at. Rules Android adds above it would win.
pub fn iptables_output_has_top_jump(output_rules: &str, chain: &str) -> bool {
    let first = output_rules.lines().map(str::trim).find(|line| line.starts_with("-A OUTPUT "));
    first.is_some_and(|line| line == format!("-A OUTPUT -j {chain}"))
}

pub fn iptables_chain_has_uids(chain_rules: &str, uids: &[u32]) -> bool {
    uids.iter().all(|uid| {
        let owner = format!("--uid-owner {uid} ");
        chain_rules.lines().any(|line| line.trim().starts_with("-A ") && format!("{line} ").contains(&owner))
    })
}

pub fn build_nft_script(uids: &[u32], port: u16, ipv6: bool) -> String {
    let apps = uids.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
    let rule = |chain: &str, target: &str, proto: &str, action: &str| {
        format!(
            "add rule inet depurate {chain} {target} meta l4proto {proto} {proto} dport 443 meta skuid {{ {apps} }} {action}\n"
        )
    };
    let redirect = format!("redirect to :{port}");
    // Priority -150 runs before Android's own chains, and Android never clears it.
    let mut script = String::from(
        "add table inet depurate\n\
         flush table inet depurate\n\
         add chain inet depurate output_nat { type nat hook output priority -150; policy accept; }\n\
         add chain inet depurate output_filter { type filter hook output priority -150; policy accept; }\n",
    );
    script += &rule("output_nat", "ip daddr != 127.0.0.0/8", "tcp", &redirect);
    script += &rule("output_filter", "", "udp", "reject");
    script += &match ipv6 {
        true => rule("output_nat", "ip6 daddr != ::1", "tcp", &redirect),
        false => rule("output_filter", "ip6 daddr != ::1", "tcp", "reject"),
    };
    script
}

pub fn nft_ruleset_intact(ruleset: &str, uids: &[u32], port: u16, ipv6: bool) -> bool {
    let redirect = format!("redirect to :{port}");
    let has = |text: &str| ruleset.contains(text);
    let mut numbers = ruleset.split(|c: char| !c.is_ascii_digit()).collect::<Vec<_>>();
    numbers.sort_unstable();
    // Newer nft versions print priority -150 by its name.
    (has("priority -150") || has("priority mangle"))
        && ["output_nat", "output_filter", &redirect, "udp dport 443"].into_iter().all(has)
        && (!ipv6 || has("ip6 daddr != ::1"))
        && uids.iter().all(|uid| numbers.binary_search(&uid.to_string().as_str()).is_ok())
}

fn has_nft() -> bool {
    stdout_of("nft", &["list", "tables"]).is_some()
}

fn delete_nft_table() {
    stdout_of("nft", &[&["delete"], NFT_TABLE].concat());
}

fn has_ip6tables() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| V6.has_table("filter"))
}

/// Many kernels cannot redirect IPv6. It is rejected there, and the apps use IPv4 instead.
fn redirects_ipv6(wanted: bool) -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    wanted && has_ip6tables() && *SUPPORTED.get_or_init(|| V6.has_table("nat"))
}

/// What a command printed, or `None` when it failed.
fn stdout_of(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).stderr(Stdio::null()).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn pipe_into(program: &str, args: &[&str], input: &str) -> Result<(), String> {
    let run = || -> std::io::Result<Output> {
        let mut command = Command::new(program);
        command.args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = command.spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            // If the tool stops reading early, its exit code tells why.
            let _ = stdin.write_all(input.as_bytes());
        }
        child.wait_with_output()
    };
    let output = run().map_err(|e| format!("{program}: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!("{program}: {}", String::from_utf8_lossy(&output.stderr).trim()))
}
