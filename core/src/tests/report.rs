//! What a bug report may say. People post them in public.

use std::io::Write;
use std::process::{Command, Stdio};

use crate::config::Config;
use crate::integrations::Listen;
use crate::media::testing::EngineEvent;
use crate::mutator::{MutationOutcome, Uncached};

/// The text after the report script has cleaned it.
fn cleaned(text: &str) -> String {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../module/report.sh");
    let mut shell = Command::new("sh")
        .args([script, "--clean"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("sh is installed");
    shell.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
    let output = shell.wait_with_output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn the_log_does_not_name_videos_channels_or_songs() {
    let outcome = MutationOutcome {
        ads_blocked: 3,
        uncached: Uncached { handles: vec!["@some-channel".into()], video_ids: vec!["dQw4w9WgXcQ".into()] },
        ..Default::default()
    };
    let song = Listen { artist: "Some Artist".into(), title: "Some Song".into(), duration_ms: 200_000 };
    let log = format!("{outcome:?} {:?}", EngineEvent::Listened(song));
    for private in ["some-channel", "dQw4w9WgXcQ", "Some Artist", "Some Song"] {
        assert!(!log.contains(private), "{log}");
    }
    assert!(log.contains("ads_blocked: 3"), "{log}");
}

#[test]
fn a_report_does_not_list_what_someone_blocks_or_supports() {
    let mut cfg = Config::default();
    cfg.feed.blocked_keywords = vec!["my-illness".into(), "my-ex".into()];
    cfg.feed.custom_filters = vec!["my-filter".into()];
    cfg.privacy.channel_whitelist = vec!["my-friend".into()];
    cfg.redact();
    let report = serde_json::to_string(&cfg).unwrap();
    assert!(!report.contains("my-"), "{report}");
    assert!(report.contains(r#""blocked_keywords":["[2 hidden]"]"#), "{report}");
}

#[test]
fn a_report_has_no_accounts_or_addresses() {
    let text = "\
Cookie: SID=aaa111; LOGIN_INFO=bbb222
authorization: SAPISIDHASH 1700000000_ccc333
Authorization: Bearer ddd444
signed in as someone@example.com
connection to Some(203.0.113.77:443), host Some(\"rr3---sn-abc123.googlevideo.com\")
connection to Some([2001:db8:85a3::8a2e]:443)
default via 192.168.7.1 dev wlan0
private_dns_specifier : ab12cd.dns.nextdns.io
";
    let report = cleaned(text);
    for private in
        ["aaa111", "bbb222", "ccc333", "ddd444", "someone", "113.77", "sn-abc123", "85a3", "8a2e", "7.1", "ab12cd"]
    {
        assert!(!report.contains(private), "{private} is still in:\n{report}");
    }
    for useful in ["dev wlan0", ".googlevideo.com", ".dns.nextdns.io", ":443"] {
        assert!(report.contains(useful), "{useful} is missing in:\n{report}");
    }
}

#[test]
fn cleaning_keeps_what_explains_a_problem() {
    let text = "\
versionName=20.51.39
[19:21:33.123][depurate-dbg] send youtubei.googleapis.com/youtubei/v1/player
host Some(\"redirector.googlevideo.com\"): DropOnesie
2026-12-22 19:21:33 [service] launching depurate-ctl daemon
thread 'main' panicked at src/proxy/mod.rs:172:9: depurate_ctl::proxy::watch
";
    assert_eq!(cleaned(text), text);
}
