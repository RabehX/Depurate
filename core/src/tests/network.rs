use super::support::*;
use crate::apps::parse_pm_uid_output;
use crate::daemon::routing::Routing;
use crate::daemon::status::engine_state;
use crate::daemon::until_next_update;
use crate::diagnostics::{check_addresses, classify_dns_ips};
use crate::ebpf::programs::*;
use crate::ebpf::{hooks_are_free, OriginalTarget};
use crate::http_client::{validate_remote_https_url, SafePublicResolver};
use crate::kernel_events::{parse_folder_events, FolderEvent, NetworkEvents};
use crate::net::*;
use crate::sockets::*;
use crate::watcher::module_turned_off;

/// The bytes of a plain structure, as the kernel would send them.
fn bytes_of<T>(value: &T) -> &[u8] {
    // SAFETY: the kernel's structures used here have no gaps between their fields.
    unsafe { std::slice::from_raw_parts((&raw const *value).cast(), size_of::<T>()) }
}

fn header_of(message: &[u8]) -> NlMsgHdr {
    // SAFETY: every message starts with a whole header.
    unsafe { message.as_ptr().cast::<NlMsgHdr>().read_unaligned() }
}

/// The interface shows this name, so it must not claim a redirect that could not be made.
#[test]
fn a_failed_redirect_is_not_reported_as_working() {
    // SAFETY: the call takes no arguments and cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        return; // As root this would change the real firewall.
    }
    let routing = Routing::new(false, "iptables");
    assert!(routing.apply(&[10126], false).is_err());
    assert_eq!(routing.backend(), "none");
}

/// Android's network service cannot start when a place it uses is shared, and then the phone restarts forever.
#[test]
fn ebpf_stays_away_from_androids_own_hooks() {
    assert!([31, 33, 34].into_iter().all(hooks_are_free));
    assert!(![35, 36, 37].into_iter().any(hooks_are_free));
    assert!(!hooks_are_free(0), "an unknown version is not worth the risk");
}

#[test]
fn only_the_apps_https_connections_are_closed() {
    let connection = |uid, port: u16, local_port: u16| {
        let header = NlMsgHdr { nlmsg_len: 88, nlmsg_type: 20, nlmsg_flags: 2, nlmsg_seq: 7, nlmsg_pid: 0 };
        let mut message =
            InetDiagMsg { idiag_family: libc::AF_INET as u8, idiag_state: 1, idiag_uid: uid, ..Default::default() };
        (message.id.idiag_sport, message.id.idiag_dport) = (local_port.to_be(), port.to_be());
        [bytes_of(&header), bytes_of(&message)].concat()
    };
    let end = NlMsgHdr { nlmsg_len: 16, nlmsg_type: 3, nlmsg_flags: 0, nlmsg_seq: 7, nlmsg_pid: 0 };
    let list = [connection(10_291, 443, 50_001), connection(10_291, 80, 50_002), connection(10_999, 443, 50_003)];
    let (found, is_done) = parse_diag_tcp443_matches(&[&list.concat(), bytes_of(&end)].concat(), &[10_291]);
    assert!(is_done);
    let [(family, state, id)] = found[..] else { panic!("{} connections", found.len()) };
    assert_eq!((u16::from_be(id.idiag_sport), u16::from_be(id.idiag_dport)), (50_001, 443));

    let destroy = build_sock_destroy_msg(family, state, id, 8);
    assert_eq!((destroy.len(), header_of(&destroy).nlmsg_type), (72, 21));
    let list = build_sock_diag_dump_msg(libc::AF_INET as u8, 7);
    assert_eq!((list.len(), header_of(&list).nlmsg_len, header_of(&list).nlmsg_type), (72, 72, 20));
}

#[test]
fn redirected_connections_remember_their_target() {
    let target = |ip: &str| {
        let ip: std::net::IpAddr = ip.parse().unwrap();
        let mut target = OriginalTarget { family: libc::AF_INET as u32, port_be: 443u16.to_be(), ..Default::default() };
        match ip {
            std::net::IpAddr::V4(ip) => target.addr[..4].copy_from_slice(&ip.octets()),
            std::net::IpAddr::V6(ip) => (target.family, target.addr) = (libc::AF_INET6 as u32, ip.octets()),
        }
        target.to_socket_addr().map(|addr| addr.to_string())
    };
    assert_eq!(target("142.250.74.46").as_deref(), Some("142.250.74.46:443"));
    assert_eq!(target("2607:f8b0:4005:80b::200e").as_deref(), Some("[2607:f8b0:4005:80b::200e]:443"));
    assert_eq!(target("::ffff:142.250.74.46").as_deref(), Some("142.250.74.46:443"));
    assert_eq!(target("127.0.0.1").or(target("::1")).or(target("0.0.0.0")), None);
}

/// The memory a kernel program sees: the fields of its context by offset, its maps, and helper results.
struct FakeKernel {
    context: BTreeMap<i16, u32>,
    uid: u32,
    /// Entries by map number and key.
    maps: BTreeMap<(i32, Vec<u8>), Vec<u8>>,
}

const COOKIE: u64 = 0x1122_3344_5566_7788;

impl FakeKernel {
    /// Runs a program the way the kernel would and returns what it decides.
    fn run(&mut self, program: &[BpfInsn]) -> u64 {
        // Pointers are numbers in different ranges: the stack grows down from STACK, the context starts at CONTEXT.
        const STACK: u64 = 0x2000;
        const CONTEXT: u64 = 0x10_0000;
        const VALUE: u64 = 0x20_0000;
        let mut memory = vec![0u8; STACK as usize];
        let mut value = Vec::new();
        let mut r = [0u64; 11];
        (r[1], r[10]) = (CONTEXT, STACK);
        let mut at = 0;
        for _ in 0..1000 {
            let BpfInsn { code, regs, off, imm } = program[at];
            let (to, from) = (usize::from(regs & 15), usize::from(regs >> 4));
            at += 1;
            let mut jump = |condition: bool| at = if condition { at.strict_add_signed(off.into()) } else { at };
            let stack = |base: u64| base.strict_add_signed(off.into()) as usize;
            match code {
                OP_MOV64_REG => r[to] = r[from],
                OP_MOV64_IMM => r[to] = imm as i64 as u64,
                OP_MOV32_IMM => r[to] = u64::from(imm as u32),
                OP_ADD64_IMM => r[to] = r[to].strict_add_signed(imm.into()),
                OP_LD_IMM64 => {
                    r[to] = imm as u64;
                    at += 1;
                }
                OP_LDX_MEM_W if r[from] == CONTEXT => r[to] = self.context[&off].into(),
                OP_LDX_MEM_DW => {
                    let start = stack(r[from] - VALUE);
                    r[to] = u64::from_ne_bytes(value[start..start + 8].try_into().unwrap());
                }
                OP_STX_MEM_W if r[to] == CONTEXT => drop(self.context.insert(off, r[from] as u32)),
                OP_STX_MEM_W => memory[stack(r[to])..][..4].copy_from_slice(&(r[from] as u32).to_ne_bytes()),
                OP_STX_MEM_DW => memory[stack(r[to])..][..8].copy_from_slice(&r[from].to_ne_bytes()),
                OP_JA => jump(true),
                OP_JEQ_IMM => jump(r[to] == imm as i64 as u64),
                OP_JNE_IMM => jump(r[to] != imm as i64 as u64),
                OP_JNE_REG => jump(r[to] != r[from]),
                OP_CALL => {
                    let map = r[1] as i32;
                    let key_len = if map == UIDS { 4 } else { 8 };
                    let entry = || (map, memory[r[2] as usize..][..key_len].to_vec());
                    r[0] = match imm {
                        1 => match self.maps.get(&entry()) {
                            Some(found) => {
                                value = found.clone();
                                VALUE
                            }
                            None => 0,
                        },
                        2 => {
                            let key = entry();
                            self.maps.insert(key, memory[r[3] as usize..][..24].to_vec());
                            0
                        }
                        3 => {
                            self.maps.remove(&entry());
                            0
                        }
                        15 => u64::from(self.uid) << 32 | u64::from(self.uid),
                        46 => COOKIE,
                        _ => panic!("unknown helper {imm}"),
                    };
                }
                OP_EXIT => return r[0],
                _ => panic!("instruction {code:#x} is not allowed on Linux 5.10"),
            }
        }
        panic!("the program does not end");
    }
}

const UIDS: i32 = 11;
const COOKIES: i32 = 12;
const PORTS: i32 = 13;
const APP: u32 = 10_291;

fn part(ip: [u8; 4]) -> u32 {
    u32::from_ne_bytes(ip)
}

/// A connection attempt of an app: IPv4 at offset 4, IPv6 at 8 to 20, port at 24, protocol at 36.
fn connecting(uid: u32, address: &[(i16, [u8; 4])], port: u16, protocol: i32) -> FakeKernel {
    let mut context: BTreeMap<i16, u32> = [4, 8, 12, 16, 20].map(|off| (off, 0)).into();
    context.extend(address.iter().map(|&(off, bytes)| (off, part(bytes))));
    context.extend([(24, port.to_be().into()), (36, protocol as u32)]);
    FakeKernel { context, uid, maps: [((UIDS, APP.to_ne_bytes().to_vec()), vec![1, 0, 0, 0])].into() }
}

const SERVER: [u8; 4] = [142, 250, 74, 46];

#[test]
fn kernel_sends_only_https_of_the_apps_to_the_proxy() {
    let program = build_connect4_prog(UIDS, None, 8443);
    let run = |uid, ip, port, protocol| {
        let mut kernel = connecting(uid, &[(4, ip)], port, protocol);
        let is_allowed = kernel.run(&program) == 1;
        (is_allowed, kernel.context[&4].to_ne_bytes(), u16::from_be(kernel.context[&24] as u16))
    };
    let (tcp, udp) = (libc::IPPROTO_TCP, libc::IPPROTO_UDP);
    assert_eq!(run(APP, SERVER, 443, tcp), (true, [127, 0, 0, 1], 8443));
    assert_eq!(run(APP, SERVER, 443, udp), (false, SERVER, 443), "QUIC is refused");
    assert_eq!(run(APP, SERVER, 80, tcp), (true, SERVER, 80));
    assert_eq!(run(APP, [127, 0, 0, 1], 443, tcp), (true, [127, 0, 0, 1], 443));
    assert_eq!(run(10_999, SERVER, 443, tcp), (true, SERVER, 443), "other apps");
    assert_eq!(run(10_999, SERVER, 443, udp), (true, SERVER, 443), "other apps");

    let program = build_udp_sendmsg_prog(UIDS);
    let send = |uid, port| connecting(uid, &[], port, udp).run(&program);
    assert_eq!((send(APP, 443), send(APP, 53), send(10_999, 443)), (0, 1, 1));
}

#[test]
fn kernel_redirects_or_refuses_ipv6() {
    let server = [(8, [0x26, 7, 0xf8, 0xb0]), (12, [0x40, 5, 8, 0xb]), (20, [0, 0, 0x20, 0xe])];
    let mut kernel = connecting(APP, &server, 443, libc::IPPROTO_TCP);
    assert_eq!(kernel.run(&build_connect6_prog(UIDS, None, 8443, true)), 1);
    let address = [8, 12, 16, 20].map(|off| kernel.context[&off]);
    assert_eq!(address, [0, 0, 0, part([0, 0, 0, 1])]);
    assert_eq!(kernel.context[&24], u32::from(8443u16.to_be()));

    let refuse = build_connect6_prog(UIDS, None, 8443, false);
    let run = |address: &[_]| connecting(APP, address, 443, libc::IPPROTO_TCP).run(&refuse);
    let mapped = (16, [0, 0, 0xff, 0xff]);
    assert_eq!(run(&server), 0);
    assert_eq!(run(&[mapped, (20, SERVER)]), 0);
    assert_eq!(run(&[(20, [0, 0, 0, 1])]), 1, "::1 is this device");
    assert_eq!(run(&[mapped, (20, [127, 0, 0, 1])]), 1, "::ffff:127.0.0.1 is this device");
}

/// First the target is noted for the socket, then under the port that the proxy will see.
#[test]
fn kernel_hands_the_target_to_the_proxy() {
    let v6 = [(8, [0x26, 7, 0xf8, 0xb0]), (12, [1; 4]), (16, [2; 4]), (20, [3; 4])];
    let programs =
        [build_connect4_prog(UIDS, Some(COOKIES), 8443), build_connect6_prog(UIDS, Some(COOKIES), 8443, true)];
    for (program, address, family) in [(&programs[0], &[(4, SERVER)][..], 2u32), (&programs[1], &v6, 10)] {
        let mut kernel = connecting(APP, address, 443, libc::IPPROTO_TCP);
        assert_eq!(kernel.run(program), 1);
        assert!(kernel.maps.contains_key(&(COOKIES, COOKIE.to_ne_bytes().to_vec())));

        kernel.context = [(0, 4), (20, family), (68, 50_001)].into();
        assert_eq!(kernel.run(&build_sock_ops_prog(COOKIES, PORTS)), 1);
        let key = [family.to_ne_bytes(), 50_001u32.to_ne_bytes()].concat();
        let mut expected = [&family.to_ne_bytes()[..], &443u16.to_be_bytes(), &[0, 0]].concat();
        expected.extend(address.iter().flat_map(|(_, bytes)| bytes));
        expected.resize(24, 0);
        assert_eq!(kernel.maps.get(&(PORTS, key)), Some(&expected));
        assert!(!kernel.maps.keys().any(|(map, _)| *map == COOKIES), "the note is used up");
    }
}

#[test]
fn downloads_never_reach_the_local_network() {
    assert!(validate_remote_https_url("https://raw.githubusercontent.com/RabehX/Depurate/main/rules.json").is_ok());
    assert!(validate_remote_https_url("http://raw.githubusercontent.com/x").is_err(), "not encrypted");
    assert!(validate_remote_https_url("https://foo.local/x").is_err());
    let local = ["127.0.0.1", "10.0.0.1", "172.16.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "localhost"];
    let local_v6 = ["::1", "fc00::1", "fe80::1", "::ffff:127.0.0.1"].map(|ip| format!("[{ip}]"));
    run_async(async {
        for host in local.map(String::from).into_iter().chain(local_v6) {
            assert!(validate_remote_https_url(&format!("https://{host}/rules.json")).is_err(), "{host}");
            for host in [&host[..], host.trim_matches(['[', ']'])] {
                assert!(SafePublicResolver::resolve_host(host).await.is_err(), "{host}");
            }
        }
        assert!(SafePublicResolver::resolve_host("").await.is_err());
        let public = SafePublicResolver::resolve_host("93.184.216.34").await.unwrap();
        assert_eq!(public[0].ip().to_string(), "93.184.216.34");
    });
}

#[test]
fn iptables_rules_cover_the_apps() {
    let v4 = V4.restore_script(&[12_022, 1_012_022], 8443, true);
    for part in [
        "*nat\n:DEPURATE_NAT - [0:0]\n-F DEPURATE_NAT\n",
        "! -d 127.0.0.0/8 -p tcp --dport 443 -m owner --uid-owner 12022 -j REDIRECT --to-ports 8443",
        "-p udp --dport 443 -m owner --uid-owner 1012022 -j REJECT",
        "*filter\n:DEPURATE_OUT - [0:0]",
    ] {
        assert!(v4.contains(part), "{part}\nmissing in\n{v4}");
    }
    let redirect = V6.restore_script(&[12_022], 8443, true);
    assert!(["*nat\n:DEPURATE_NAT6", "! -d ::1/128", "--to-ports 8443"].iter().all(|part| redirect.contains(part)));
    let refuse = V6.restore_script(&[12_022], 8443, false);
    assert!(!refuse.contains("*nat"));
    assert!(refuse.contains("! -d ::1/128 -p tcp --dport 443 -m owner --uid-owner 12022 -j REJECT"));
}

/// Android adds its own rules again after network changes, which can push ours down or remove them.
#[test]
fn lost_iptables_rules_are_noticed() {
    let is_first = |rules: &str| iptables_output_has_top_jump(&format!("-P OUTPUT ACCEPT\n{rules}"), "DEPURATE_NAT");
    assert!(is_first("-A OUTPUT -j DEPURATE_NAT\n-A OUTPUT -j oem_out\n"));
    assert!(!is_first("-A OUTPUT -j oem_out\n-A OUTPUT -j DEPURATE_NAT\n"));
    assert!(!is_first("-A OUTPUT -j bw_OUTPUT\n"));

    let rule = |uid| {
        let app = format!("-m owner --uid-owner {uid} -j REDIRECT --to-ports 8443");
        format!("-A DEPURATE_NAT ! -d 127.0.0.0/8 -p tcp -m tcp --dport 443 {app}\n")
    };
    let has_both = |rules: String| iptables_chain_has_uids(&format!("-N DEPURATE_NAT\n{rules}"), &[10_126, 10_127]);
    assert!(has_both(rule(10_126) + &rule(10_127)));
    assert!(!has_both(rule(10_126)) && !has_both(String::new()));
}

#[test]
fn nft_rules_cover_the_apps_and_their_loss_is_noticed() {
    let both = build_nft_script(&[10_126, 10_127], 8443, true);
    for part in ["flush table inet depurate", "priority -150", "ip daddr != 127.0.0.0/8", "ip6 daddr != ::1"] {
        assert!(both.contains(part), "{part}");
    }
    let v4_only = build_nft_script(&[10_126], 8443, false);
    assert!(v4_only.contains("output_filter ip6 daddr != ::1") && v4_only.contains("reject"));

    let listed = "table inet depurate {
\tchain output_nat {
\t\ttype nat hook output priority mangle; policy accept;
\t\tip daddr != 127.0.0.0/8 tcp dport 443 meta skuid { 10126, 10127 } redirect to :8443
\t\tip6 daddr != ::1 tcp dport 443 meta skuid { 10126, 10127 } redirect to :8443
\t}
\tchain output_filter {
\t\ttype filter hook output priority mangle; policy accept;
\t\tudp dport 443 meta skuid { 10126, 10127 } reject
\t}
}";
    assert!(nft_ruleset_intact(listed, &[10_126, 10_127], 8443, true));
    assert!(!nft_ruleset_intact(listed, &[10_126, 10_127, 10_999], 8443, true));
    assert!(!nft_ruleset_intact("table inet depurate {\n}\n", &[10_126], 8443, true));
}

#[test]
fn kernel_events_are_read() {
    let event = libc::inotify_event { wd: 3, mask: libc::IN_MOVED_TO, cookie: 0, len: 16 };
    let packages = [bytes_of(&event), b"packages.list\0\0\0"].concat();
    let expected = FolderEvent { watch: 3, name: Some("packages.list".into()) };
    assert_eq!(parse_folder_events(&packages.repeat(2)), [expected.clone(), expected]);
    assert_eq!(parse_folder_events(&packages[..packages.len() - 1]), [], "cut off");
    run_async(async { assert!(NetworkEvents::new().is_ok()) });
}

#[test]
fn app_ids_are_read_for_every_android_user() {
    let mut found = BTreeMap::from([(YOUTUBE.to_owned(), BTreeSet::new())]);
    parse_pm_uid_output("package:com.google.android.youtube uid:10291,1010291\npackage:other uid:10050\n", &mut found);
    assert_eq!(found, [(YOUTUBE.to_owned(), [10_291, 1_010_291].into())].into());
}

#[test]
fn blocked_watch_history_host_is_noticed() {
    let is_blocked = |ips: &[&str]| {
        let ips: Vec<_> = ips.iter().map(|ip| ip.parse().unwrap()).collect();
        let report = classify_dns_ips("s.youtube.com", &ips);
        assert_ne!(report.ok, report.blocked);
        report.blocked
    };
    assert!(!is_blocked(&["142.250.74.46"]));
    assert!(is_blocked(&["0.0.0.0"]) && is_blocked(&["::1"]) && is_blocked(&[]));
}

/// With temporary root there is no reboot after a module is turned off, so the engine has to notice it.
#[tokio::test]
async fn the_engine_notices_when_its_module_is_turned_off() {
    let wait = |module: PathBuf, limit| async move {
        tokio::time::timeout(Duration::from_millis(limit), module_turned_off(&module)).await.is_ok()
    };
    for flag in ["disable", "remove"] {
        let module = temp_test_dir(flag);
        std::fs::write(module.join("module.prop"), "id=depurate").unwrap();
        assert!(!wait(module.to_path_buf(), 100).await, "the module is on");

        let engine = tokio::spawn(wait(module.to_path_buf(), 2000));
        tokio::time::sleep(Duration::from_millis(50)).await;
        std::fs::write(module.join("update"), "").unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!engine.is_finished(), "another file means nothing");
        std::fs::write(module.join(flag), "").unwrap();
        assert!(engine.await.unwrap(), "{flag} appeared while the engine ran");

        assert!(wait(module.to_path_buf(), 100).await, "{flag} was there before");
    }
}

/// The phone is often offline when the engine starts, and then the rules stayed old for a day.
#[test]
fn a_failed_rules_update_is_tried_again_soon() {
    let minutes = |failures| until_next_update(failures).as_secs() / 60;
    assert_eq!([0, 1, 2, 3, 4].map(minutes), [24 * 60, 1, 2, 4, 8]);
    assert_eq!([12, 40, u32::MAX].map(minutes), [24 * 60; 3], "never less often than once a day");
}

#[test]
fn privacy_check_says_which_addresses_are_read() {
    let mut cfg = Config::default();
    cfg.privacy.ghost_mode = true;
    let mut rules = Rules::default();
    let usual = check_addresses(&cfg, &rules);
    assert!(usual.ok && usual.detail.contains("googlevideo.com"), "the video servers are asked too: {}", usual.detail);
    rules.intercept_hosts.push("accounts.google.com".into());
    assert!(!check_addresses(&cfg, &rules).ok);
}

#[test]
fn engine_is_not_called_active_while_traffic_goes_past_it() {
    assert_eq!(engine_state(false, "none", 1), "unrouted");
    assert_eq!(engine_state(false, "iptables", 1), "active");
    assert_eq!(engine_state(false, "none", 0), "active", "nothing to route is not a failure");
    assert_eq!(engine_state(true, "none", 1), "paused");
}
