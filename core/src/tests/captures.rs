//! Edits real answers from YouTube. See the note in `mod.rs` on how to run these.

use super::support::*;
use std::collections::HashSet;

const VIDEO_CARD: &str = "video_lockup_with_attachment.eml";

/// The parts of a feed answer that hold cards. Field 777 keeps the templates of every card.
fn cards_of(feed: &[u8]) -> Vec<u8> {
    let chunks = decode_fields(feed).unwrap().into_iter().filter(|field| field.number == 1);
    let parts = chunks.flat_map(|chunk| decode_fields(chunk.as_borrowed_bytes().unwrap()).unwrap());
    parts.filter(|part| matches!(part.number, 9 | 10)).flat_map(|part| part.as_bytes().unwrap().to_vec()).collect()
}

fn get_watch(name: &str, cfg: &Config, enr: &ExternalEnrichment) -> (Vec<u8>, MutationOutcome) {
    mutate_get_watch(&read_fixture(name), cfg, &Rules::default(), enr)
}

fn all_captures() -> Vec<(String, Vec<u8>)> {
    let folders = fs::read_dir(fixture_dir()).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path.is_dir());
    let files = folders.flat_map(|folder| fs::read_dir(folder).unwrap()).map(|entry| entry.unwrap().path());
    let mut files: Vec<_> = files.filter(|path| path.extension().is_some_and(|ext| ext == "pb")).collect();
    files.sort();
    files
        .iter()
        .map(|path| (path.file_name().unwrap().to_string_lossy().into_owned(), fs::read(path).unwrap()))
        .collect()
}

fn path_of(capture: &str) -> &'static str {
    let known = [
        ("streaming_browse", "/youtubei/v1/streaming_browse"),
        ("get_watch", "/youtubei/v1/get_watch"),
        ("reel_watch_sequence", "/youtubei/v1/reel/reel_watch_sequence"),
        ("reel_item_watch", "/youtubei/v1/reel/reel_item_watch"),
        ("search", "/youtubei/v1/search"),
        ("guide", "/youtubei/v1/guide"),
        ("next", "/youtubei/v1/next"),
        ("player", "/youtubei/v1/player"),
        ("browse", "/youtubei/v1/browse"),
    ];
    known.iter().find(|(name, _)| capture.contains(name)).unwrap_or_else(|| panic!("{capture}")).1
}

#[test]
#[ignore = "needs real captures"]
fn shorts_tab_is_removed() {
    let guide = read_fixture(SAMPLE_GUIDE);
    let (edited, outcome) = mutate_guide(&guide, &Config::default(), &Rules::default());
    let tabs = |guide: &[u8]| field_at(guide, &[4]).unwrap().as_bytes().unwrap().to_vec();
    assert!(has(&tabs(&guide), "FEshorts") && !has(&tabs(&edited), "FEshorts"));
    assert_eq!(outcome.shorts_filtered, 1);
}

#[test]
#[ignore = "needs real captures"]
fn video_is_described() {
    let describe = |name| get_watch_meta(&read_fixture(name), &Rules::default());
    let video = describe(SAMPLE_GET_WATCH);
    assert_eq!(video.video_id.as_deref(), Some("aqz-KE-bpKQ"));
    assert_eq!((video.channel_id.as_deref(), video.duration_ms), (Some("UCSMOQeBJ2RAnuFungnQOxLg"), Some(635_000)));
    let video = describe(SAMPLE_GET_WATCH_AUDIO);
    assert_eq!(video.video_id.as_deref(), Some("0e3GPea1Tyg"));
    assert_eq!((video.channel_id.as_deref(), video.duration_ms), (Some("UCX6OQ3DkcsbYNE6H8uQQuVA"), Some(1_541_000)));
}

#[test]
#[ignore = "needs real captures"]
fn video_gets_dislikes_a_new_title_and_background_play() {
    let mut cfg = Config::default();
    cfg.playback.disable_av1 = true;
    cfg.playback.max_video_height = 720;
    cfg.integrations.dearrow = true;
    let title = "Big Buck Bunny (Blender Short)";
    let enr = ExternalEnrichment { ryd_dislikes: Some(48), dearrow_title: Some(title.into()), ..Default::default() };
    let (edited, outcome) = get_watch(SAMPLE_GET_WATCH, &cfg, &enr);
    assert!(["111K · 48", "1.3K · 48", title].iter().all(|text| has(&edited, text)));
    assert!(has_note(&outcome, "video:no_av1") && !outcome.wanted.as_ref().unwrap().videos.is_empty());
    assert_eq!((outcome.ryd_injected, outcome.dearrow_applied), (2, 1));
    let playability = [1, 2, 2];
    assert!([11, 21].iter().all(|&field| field_at(&edited, &[&playability[..], &[field]].concat()).is_some()));

    cfg.playback.radio_mode = true;
    let (_, outcome) = get_watch(SAMPLE_GET_WATCH, &cfg, &enr);
    assert!(has_note(&outcome, "video:radio_mode"));
    let audio_only = |cfg: &mut Config| cfg.playback.music_audio_only = true;
    let mut cfg = Config::default();
    audio_only(&mut cfg);
    let (edited, _) = get_watch(SAMPLE_GET_WATCH, &cfg, &enr);
    assert!(!has(&edited, "video/mp4") && !has(&edited, "video/webm") && has(&edited, "audio/"));
}

#[test]
#[ignore = "needs real captures"]
fn video_with_ads_and_dubbed_audio_is_cleaned() {
    let mut cfg = Config::default();
    cfg.playback.disable_auto_captions = true;
    cfg.feed.hide_endscreen_cards = true;
    let edit = |cfg: &Config| get_watch(SAMPLE_GET_WATCH_AUDIO, cfg, &ExternalEnrichment::default());
    let (edited, outcome) = edit(&cfg);
    // 11 ads, and the message that asks for more of them.
    assert_eq!(outcome.ads_blocked, 12);
    assert!(outcome.onesie_stripped >= 40 && !has(&edited, "initplayback"));
    for note in
        ["pr:strip_promo_msg", "audio:orig_only", "audio:no_drc", "pr:strip_endscreen", "pr:disable_auto_captions"]
    {
        assert!(has_note(&outcome, note), "{note}");
    }
    // The server chooses the formats of this video, so the list stays complete.
    assert!(["en-US.4", "ar.3", "es.3"].iter().all(|track| has(&edited, track)));
    assert_eq!(outcome.wanted.unwrap().track.as_deref(), Some("en-US.4"));

    cfg.privacy.channel_whitelist.push("UCX6OQ3DkcsbYNE6H8uQQuVA".into());
    assert_eq!(edit(&cfg).1.ads_blocked, 0);
}

#[test]
#[ignore = "needs real captures"]
fn feeds_lose_shorts_and_ads_but_keep_videos() {
    let mut cfg = Config::default();
    for (name, unwanted) in [
        (SAMPLE_STREAMING_BROWSE, &["shorts_video_cell.eml", "initplayback"][..]),
        (
            SAMPLE_STREAMING_BROWSE_AUDIO,
            &["shorts_video_cell.eml", "video_display_button_group_layout.eml", "googleadservices.com"],
        ),
    ] {
        let raw = read_fixture(name);
        let (edited, outcome) = mutate_streaming_browse(&raw, &cfg, &Rules::default());
        assert!(outcome.shorts_filtered >= 1);
        for text in unwanted {
            assert!(has(&cards_of(&raw), text) && !has(&cards_of(&edited), text), "{name}: {text}");
        }
        assert!(has(&cards_of(&edited), "lockup.eml"));
    }

    let raw = read_fixture(SAMPLE_STREAMING_BROWSE);
    let len_with = |cfg: &Config| mutate_streaming_browse(&raw, cfg, &Rules::default()).0.len();
    let normal = len_with(&cfg);
    cfg.feed.focus_mode = true;
    assert!(normal > raw.len() / 2 && len_with(&cfg) < normal);
}

#[test]
#[ignore = "needs real captures"]
fn early_video_starts_are_all_removed() {
    let mut cfg = Config::default();
    cfg.feed.hide_shorts_shelves = false;
    cfg.feed.hide_feed_ads = false;
    cfg.feed.hide_endscreen_cards = false;
    let feed = mutate_streaming_browse(&read_fixture(SAMPLE_STREAMING_BROWSE), &cfg, &Rules::default());
    let video = get_watch(SAMPLE_GET_WATCH, &cfg, &ExternalEnrichment::default());
    for ((edited, outcome), expected) in [(feed, 28), (video, 43)] {
        assert_eq!(outcome.onesie_stripped, expected);
        assert!(!has(&edited, "initplayback"));
    }
}

#[test]
#[ignore = "needs real captures"]
fn regional_ads_are_removed() {
    for (name, unwanted, min_ads) in [
        ("fr_next_cont_samples/03_youtubei_v1_next.pb", &["Sponsored", "googleadservices.com", "pagead/aclk"][..], 2),
        ("fr_leak_samples/02_youtubei_v1_next.pb", &["googleadservices.com", "pagead/aclk"], 3),
        ("fr_next_cont_samples/02_youtubei_v1_get_watch.pb", &["Sponsored", "pagead/aclk"], 3),
        ("wd_us_wn_samples/02_youtubei_v1_get_watch.pb", &["Sponsored"], 2),
    ] {
        let raw = read_fixture(name);
        let policy = policy(&Config::default(), &Rules::default());
        let enr = ExternalEnrichment::default();
        let (edited, outcome) = mutate_response(path_of(name), &raw, &policy, &enr, Lookups::default());
        let edited = edited.unwrap();
        for text in unwanted {
            assert!(has(&raw, text) && !has(&edited, text), "{name}: {text}");
        }
        assert!(outcome.ads_blocked >= min_ads, "{name}: {}", outcome.ads_blocked);
        assert_eq!(count(&edited, VIDEO_CARD), count(&raw, VIDEO_CARD), "{name}: every video stays");
    }
}

/// The description for screen readers still says it once for each video.
#[test]
#[ignore = "needs real captures"]
fn shopping_labels_are_removed_from_real_videos() {
    let mut cfg = all_switches(false);
    cfg.feed.hide_merch_shopping = true;
    cfg.feed.hide_feed_ads = true;
    let (bag, commission) = ("yt_outline_experimental_bag", "Earns commission");
    for name in ["wd_shopping_samples/01_youtubei_v1_search.pb", "wd_shopping_samples/02_youtubei_v1_search.pb"] {
        let raw = read_fixture(name);
        let (edited, _) = mutate_browse(&raw, &cfg, &Rules::default());
        assert!(count(&raw, bag) >= 2 && !has(&edited, bag), "{name}");
        assert_eq!(count(&edited, commission), count(&raw, bag), "{name}");
        assert_eq!(count(&edited, VIDEO_CARD), count(&raw, VIDEO_CARD), "{name}");
    }
    let raw = read_fixture("wd_home_shop2/04_youtubei_v1_streaming_browse.pb");
    let (edited, _) = mutate_streaming_browse(&raw, &cfg, &Rules::default());
    assert!(!has(&edited, commission) && !has(&edited, "gstatic.com/shopping"));
    assert_eq!(count(&edited, VIDEO_CARD), count(&raw, VIDEO_CARD));
}

/// Reading and writing keeps every byte, no edit breaks a message, and a second pass finds nothing more.
#[test]
#[ignore = "needs real captures"]
fn every_capture_survives_every_profile() {
    let mut focus = Config::default();
    focus.feed.focus_mode = true;
    let mut ads_only = all_switches(false);
    ads_only.playback.block_ads = true;
    ads_only.feed.hide_feed_ads = true;
    let profiles = [Config::default(), everything_on(), all_switches(false), focus, ads_only];
    let policies = profiles.map(|cfg| policy(&cfg, &Rules::default()));
    let enr = ExternalEnrichment {
        ryd_dislikes: Some(12_345),
        dearrow_title: Some("Clean title".into()),
        original_title: Some("Original title".into()),
        ..Default::default()
    };
    let captures = all_captures();
    assert!(captures.len() >= 30, "only {} captures", captures.len());
    let mut seen = HashSet::new();
    for (name, raw) in captures.iter().filter(|(_, raw)| seen.insert(raw)) {
        assert_eq!(&encode_fields(&decode_fields(raw).unwrap()), raw, "{name}");
        for (profile, policy) in policies.iter().enumerate() {
            let edit = |buf: &[u8]| mutate_response(path_of(name), buf, policy, &enr, Lookups::default());
            let (edited, _) = edit(raw);
            let Some(edited) = edited else { continue };
            assert_ne!(profile, 2, "{name} was edited with everything off");
            assert!(decode_fields(&edited).is_ok(), "{name}, profile {profile}");
            let (_, again) = edit(&edited);
            let more = [again.ads_blocked, again.shorts_filtered, again.ai_channels_filtered];
            assert_eq!(more, [0; 3], "{name}, profile {profile}: {:?}", again.notes);
        }
    }
}

#[test]
#[ignore = "needs real captures"]
fn watch_pages_can_be_edited_in_parts() {
    let rules = Rules::default();
    let dearrow = |cfg: &mut Config| cfg.integrations.dearrow = true;
    let mut titled = Config::default();
    dearrow(&mut titled);
    let mut everything = everything_on();
    dearrow(&mut everything);
    let mut pages = 0;
    for (name, page) in all_captures().into_iter().filter(|(name, _)| name.contains("get_watch")) {
        let video = get_watch_meta(&page, &rules);
        let enr = ExternalEnrichment {
            ryd_dislikes: Some(48),
            dearrow_title: Some("Another title".into()),
            shown_title: video.title,
            ..Default::default()
        };
        for cfg in [&Config::default(), &titled, &everything, &all_switches(true), &all_switches(false)] {
            let whole = mutate_get_watch(&page, cfg, &rules, &enr).0;
            let parts = decode_fields(&page).unwrap();
            assert!(parts.len() > 2, "{name}");
            let edited = parts.iter().map(|part| encode_fields(std::slice::from_ref(part)));
            let edited: Vec<u8> = edited.flat_map(|part| mutate_get_watch(&part, cfg, &rules, &enr).0).collect();
            assert!(edited == whole, "{name}");
        }
        pages += 1;
    }
    assert!(pages > 0);
}
