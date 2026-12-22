use super::support::*;
use serde_json::{json, Value};

#[test]
fn settings_are_changed_by_path_and_kept_in_range() {
    let mut cfg = Config::default();
    assert_eq!(cfg.get_dot_path("playback.block_ads").unwrap(), true);
    for (path, value, stored) in [
        ("playback.block_ads", "false", json!(false)),
        ("theme.mode", "\"amoled\"", json!("amoled")),
        ("theme.mode", "material_you", json!("material_you")),
        ("feed.hide_watched_threshold", "150", json!(100)),
        (
            "integrations.sponsorblock_categories",
            r#"["sponsor","music_offtopic"]"#,
            json!(["sponsor", "music_offtopic"]),
        ),
        ("integrations.rules_auto_update", "false", json!(false)),
    ] {
        cfg.set_dot_path(path, value).unwrap();
        assert_eq!(cfg.get_dot_path(path).unwrap(), stored, "{path}");
    }
    assert_eq!(cfg.integrations.rules_url, crate::config::DEFAULT_RULES_URL);
    cfg.set_dot_path("rules.url", "\"https://example.com/rules.json\"").unwrap();
    assert_eq!(cfg.integrations.rules_url, "https://example.com/rules.json");
    assert!(cfg.set_dot_path("nonexistent.field", "true").is_err());

    let dir = temp_test_dir("cfg");
    cfg.save_to(&dir.join("config.json")).unwrap();
    assert_eq!(Config::load_from(&dir.join("config.json")), cfg);
}

/// Run with `UPDATE_DEFAULTS=1` after changing a default.
#[test]
fn web_app_starts_from_the_same_defaults() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../webui/src/defaults.json");
    if std::env::var_os("UPDATE_DEFAULTS").is_some() {
        fs::write(file, serde_json::to_string_pretty(&Config::default()).unwrap() + "\n").unwrap();
    }
    let web: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(web, json!(Config::default()));
}

#[test]
fn leaving_a_mode_restores_the_users_own_choices() {
    let mut own = Config::default();
    own.feed.hide_shorts_tab = false;
    own.feed.hide_shorts_shelves = false;
    own.feed.hide_related_videos = true;
    own.playback.background_play = false;
    let mut cfg = own.clone();
    cfg.apply_mode("focus").unwrap();
    assert!(cfg.feed.focus_mode && !cfg.feed.hide_shorts_tab);
    cfg.apply_mode("radio").unwrap();
    assert!(cfg.playback.radio_mode && !cfg.feed.focus_mode);
    cfg.apply_mode("normal").unwrap();
    assert_eq!(cfg, own);
}

#[test]
fn focus_schedule_can_pass_midnight() {
    let is_on = |schedule: &str, hours: [u16; 4]| {
        hours.map(|hour| crate::config::is_focus_schedule_active(schedule, hour * 60))
    };
    assert_eq!(is_on("09:00-17:00", [8, 9, 16, 17]), [false, true, true, false]);
    assert_eq!(is_on("22:00-07:00", [21, 22, 6, 7]), [false, true, true, false]);
    assert_eq!(is_on("nonsense", [0, 9, 12, 23]), [false; 4]);
}

#[test]
fn one_bad_setting_does_not_reset_the_others() {
    let dir = temp_test_dir("cfg_salvage");
    let path = dir.join("config.json");
    let mut cfg = Config::default();
    cfg.integrations.listenbrainz_token = "my-token".into();
    cfg.feed.blocked_keywords = vec!["spam".into()];
    cfg.playback.block_ads = false;
    cfg.save_to(&path).unwrap();
    let saved = fs::read_to_string(&path).unwrap();
    let damaged = saved.replace("\"daily_video_limit\":0", "\"daily_video_limit\":-1");
    assert_ne!(saved, damaged);
    fs::write(&path, damaged).unwrap();
    assert_eq!(Config::load_from(&path), cfg);
}

#[test]
fn saving_over_an_unreadable_file_keeps_a_copy() {
    let dir = temp_test_dir("cfg_backup");
    let (path, copy) = (dir.join("config.json"), dir.join("config.json.damaged"));
    Config::default().save_to(&path).unwrap();
    Config::default().save_to(&path).unwrap();
    assert!(!copy.exists(), "a healthy file needs no copy");

    let cut_off = r#"{"feed":{"blocked_keywords":["spam""#;
    fs::write(&path, cut_off).unwrap();
    Config::load_from(&path).save_to(&path).unwrap();
    assert_eq!(fs::read_to_string(&copy).unwrap(), cut_off);
    assert_eq!(fs::metadata(&copy).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(Config::load_from(&path), Config::default());
}

#[test]
fn changes_made_at_the_same_time_are_all_kept() {
    let dir = temp_test_dir("cfg_lock");
    let path = dir.join("config.json");
    let add_word = |i| {
        let push = |cfg: &mut Config| {
            cfg.feed.blocked_keywords.push(format!("word{i}"));
            Ok(())
        };
        Config::update_at(&path, push).unwrap();
    };
    std::thread::scope(|scope| (0..16).for_each(|i| drop(scope.spawn(move || add_word(i)))));
    assert_eq!(Config::load_from(&path).feed.blocked_keywords.len(), 16);
}

#[test]
fn account_keys_never_leave_the_device() {
    let mut cfg = Config::default();
    cfg.integrations.listenbrainz_token = "secret-a".into();
    cfg.integrations.lastfm_api_key = "secret-b".into();
    cfg.integrations.lastfm_api_secret = "secret-c".into();
    assert!(!cfg.integrations.has_lastfm_scrobble());
    cfg.integrations.lastfm_session_key = "secret-d".into();
    assert!(cfg.integrations.has_lastfm_scrobble());
    cfg.feed.hide_mixes = true;
    let exported = cfg.export_json().unwrap();
    assert!(!exported.contains("secret-"), "{exported}");

    assert_eq!(Config::from_import(&exported, &cfg).unwrap(), cfg, "the saved keys stay");
    let on_new_phone = Config::from_import(&exported, &Config::default()).unwrap();
    assert!(on_new_phone.feed.hide_mixes);
    assert!(on_new_phone.integrations.listenbrainz_token.is_empty());

    // A report must not turn into a real key when it is imported. A new key still can.
    let mut report = cfg.clone();
    report.redact();
    let report = serde_json::to_string(&report).unwrap();
    assert!(!report.contains("secret-") && report.matches("[redacted]").count() == 4);
    assert_eq!(Config::from_import(&report, &cfg).unwrap(), cfg);
    let with_key = r#"{"integrations":{"listenbrainz_token":"new"}}"#;
    assert_eq!(Config::from_import(with_key, &cfg).unwrap().integrations.listenbrainz_token, "new");
    assert!(Config::from_import("not json", &cfg).is_err());
}

#[test]
fn published_rules_are_valid() {
    let rules = Rules::from_json(DEFAULT_RULES_JSON).unwrap();
    assert_eq!(rules.version, Rules::default().version);
    assert!(rules.should_drop_ghost_path("/api/stats/watchtime?v=123"));
    assert!(rules.should_drop_ghost_path("/api/stats/playback"));
    assert!(!rules.should_drop_ghost_path("/youtubei/v1/get_watch"));
}

/// Rules are downloaded, so a bad or hostile file must not be able to break or widen the filter.
#[test]
fn downloaded_rules_are_checked() {
    let with = |path: &str, value: Value| {
        let mut rules: Value = serde_json::from_str(DEFAULT_RULES_JSON).unwrap();
        *rules.pointer_mut(path).unwrap() = value;
        Rules::from_json(&rules.to_string())
    };
    assert!(with("/version", json!(0)).is_err());
    assert!(with("/intercept_hosts", json!([])).is_err());
    assert!(with("/feed/ad_markers", json!([])).is_err());

    let hosts = json!(["youtubei.googleapis.com", "bank.example.com", "accounts.google.com"]);
    assert_eq!(with("/intercept_hosts", hosts).unwrap().intercept_hosts, ["youtubei.googleapis.com"]);
    let ghost = with("/ghost_hosts", json!(["evil.com"])).unwrap().ghost_hosts;
    assert_eq!(ghost, ["www.youtube.com", "s.youtube.com"]);
    let onesie = with("/onesie_block_hosts", json!(["attacker.net"])).unwrap().onesie_block_hosts;
    assert_eq!(onesie, ["redirector.googlevideo.com"]);
}

/// `rules.json` on GitHub serves every version that is still installed, older and newer.
#[test]
fn rules_for_other_versions_still_work() {
    let mut rules: Value = serde_json::from_str(DEFAULT_RULES_JSON).unwrap();
    rules["version"] = json!(7);
    rules["feed"]["ad_markers"] = json!(["new_ad"]);
    rules["feed"].as_object_mut().unwrap().remove("live_chat_markers");
    rules.as_object_mut().unwrap().remove("ryd");
    rules["feed"]["from_the_future"] = json!(["x"]);
    let read = Rules::from_json(&rules.to_string()).unwrap();
    assert_eq!((read.version, &read.feed.ad_markers[..]), (7, &["new_ad".to_string()][..]));
    let built_in = Rules::default();
    assert_eq!(read.feed.live_chat_markers, built_in.feed.live_chat_markers, "missing fields keep the built-in value");
    assert_eq!(read.ryd.video_like_entity_ext, built_in.ryd.video_like_entity_ext);

    for not_rules in ["{}", r#"{"message":"Not Found"}"#, "[]", "7", "null"] {
        assert!(Rules::from_json(not_rules).is_err(), "{not_rules}");
    }
}

/// Reading forgives unknown and missing fields, so a typo in our own file has to be caught here.
#[test]
fn published_rules_have_no_typos() {
    let written: Value = serde_json::from_str(DEFAULT_RULES_JSON).unwrap();
    assert_eq!(written, serde_json::to_value(Rules::default()).unwrap());
}

#[test]
fn files_are_private_and_get_old() {
    use crate::files::{is_stale, save_private};
    let dir = temp_test_dir("files");
    let path = dir.join("new/folder/file");
    assert!(is_stale(&path, Duration::from_secs(60)), "missing");
    save_private(&path, b"data").unwrap();
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(!is_stale(&path, Duration::from_secs(60)) && is_stale(&path, Duration::ZERO));
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1, "no temporary file is left");
}

#[test]
fn daily_limit_counts_different_videos() {
    use crate::daily::DailyTracker;
    let dir = temp_test_dir("daily");
    let load = || DailyTracker::load_from(dir.join("usage.json"));
    let tracker = load();
    let watch = |id| tracker.check_and_record(id, 2);
    assert_eq!([watch("a"), watch("b"), watch("a")], [None; 3]);
    assert_eq!(watch("c"), Some(2));
    assert_eq!(watch("b"), None, "watching it again is fine");
    assert_eq!(tracker.check_and_record("c", 0), None, "no limit");
    assert_eq!(load().count_today(), 2, "survives a restart");
    tracker.reset_today().unwrap();
    assert_eq!((watch("c"), load().count_today()), (None, 1));
}

#[test]
fn cache_forgets_what_was_unused_longest() {
    let cache = crate::cache::Cache::new(2, Duration::from_secs(60));
    cache.insert("a", 1);
    cache.insert("b", 2);
    assert_eq!(cache.get("a"), Some(1));
    cache.insert("c", 3);
    assert_eq!([cache.get("a"), cache.get("b"), cache.get("c")], [Some(1), None, Some(3)]);
    let expired = crate::cache::Cache::new(2, Duration::ZERO);
    expired.insert("a", 1);
    assert_eq!(expired.get("a"), None);
}

#[test]
fn md5_matches_the_standard() {
    for (text, hash) in [
        ("", "d41d8cd98f00b204e9800998ecf8427e"),
        ("abc", "900150983cd24fb0d6963f7d28e17f72"),
        ("message digest", "f96b697d7cb7938d525a2f31aaf161d0"),
    ] {
        assert_eq!(crate::md5::md5_hex(text.as_bytes()), hash);
    }
}

/// Last.fm rejects a request unless the values are signed in the order of their names.
#[test]
fn lastfm_requests_are_signed() {
    use crate::integrations::{lastfm_body, Listen};
    let mut cfg = Config::default().integrations;
    cfg.lastfm_api_key = "key".into();
    cfg.lastfm_api_secret = "secret".into();
    cfg.lastfm_session_key = "session".into();
    let listen = Listen { artist: "Sigur Rós".into(), title: "A & B".into(), duration_ms: 200_000 };
    let body = lastfm_body(&cfg, &listen, 1000);
    assert!(body.contains("artist=Sigur%20R%C3%B3s") && body.contains("A%20%26%20B"), "{body}");
    let mut fields: Vec<(String, String)> = url_decode_pairs(&body);
    let signature = fields.iter().position(|(name, _)| name == "api_sig").map(|i| fields.remove(i).1).unwrap();
    fields.retain(|(name, _)| name != "format");
    fields.sort();
    let signed: String = fields.iter().flat_map(|(name, value)| [name.as_str(), value]).collect();
    assert_eq!(signature, crate::md5::md5_hex((signed + "secret").as_bytes()));
}

fn url_decode_pairs(body: &str) -> Vec<(String, String)> {
    let decode = |text: &str| {
        let mut bytes = Vec::new();
        let mut parts = text.split('%');
        bytes.extend(parts.next().unwrap().bytes());
        for part in parts {
            bytes.push(u8::from_str_radix(&part[..2], 16).unwrap());
            bytes.extend(part[2..].bytes());
        }
        String::from_utf8(bytes).unwrap()
    };
    body.split('&')
        .map(|pair| pair.split_once('=').unwrap())
        .map(|(name, value)| (decode(name), decode(value)))
        .collect()
}
