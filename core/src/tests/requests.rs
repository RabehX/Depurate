use super::support::*;

const BROWSE: &str = "/youtubei/v1/browse";

/// What an app says about its device: a phone screen, and which video formats it can play.
fn device() -> Vec<u8> {
    let format =
        |codec| nested(&[1], encode_fields(&[Field::varint(1, codec), Field::varint(3, 1080), Field::varint(4, 1920)]));
    let (avc, vp9) = (format(2), format(4));
    let client = encode_fields(&[
        Field::varint(37, 412),
        Field::varint(38, 915),
        Field::varint(46, 1),
        Field::bytes(110, [avc, vp9].concat()),
    ]);
    nested(&[1, 1], client)
}

#[test]
fn requests_describe_the_device_that_the_user_wants() {
    let mut cfg = Config::default();
    cfg.playback.skip_content_warning = true;
    cfg.playback.spoof_4k_dimensions = true;
    cfg.playback.disable_vp9 = true;
    cfg.playback.disable_av1 = false;
    cfg.feed.form_factor = "tablet".into();
    let edit = |path, request: &[u8]| mutate_outgoing_request(path, request, &cfg, false);

    let player = edit("/youtubei/v1/player", &[device(), nested(&[2], "dQw4w9WgXcQ")].concat()).unwrap();
    assert_eq!([3, 5].map(|field| number_at(&player, &[field])), [Some(1); 2], "warnings are confirmed");
    assert_eq!([37, 38].map(|size| number_at(&player, &[1, 1, size])), [Some(1440), Some(2560)]);
    let formats = field_at(&player, &[1, 1, 110]).unwrap();
    assert_eq!(decode_fields(formats.as_bytes().unwrap()).unwrap().len(), 1, "VP9 is gone");
    assert_eq!([1, 3, 4].map(|field| number_at(&player, &[1, 1, 110, 1, field])), [Some(2), Some(2160), Some(3840)]);

    let watch = edit("/youtubei/v1/get_watch", &[device(), nested(&[2, 2], "dQw4w9WgXcQ")].concat()).unwrap();
    assert_eq!([3, 5].map(|field| number_at(&watch, &[2, field])), [Some(1); 2]);
    assert_eq!(number_at(&watch, &[1, 1, 46]), Some(2), "tablet");

    assert!(edit("/youtubei/v1/guide", &device()).is_none(), "a tablet has other tabs");
}

#[test]
fn app_version_and_car_layout_are_sent() {
    let mut cfg = Config::default();
    cfg.playback.spoof_app_version = "19.47.53".into();
    cfg.feed.form_factor = "automotive".into();
    let edited = mutate_outgoing_request(BROWSE, &nested(&[1, 1, 17], "21.50.522"), &cfg, false).unwrap();
    assert_eq!(text_at(&edited, &[1, 1, 17]), Some("19.47.53"));
    assert_eq!(number_at(&edited, &[1, 1, 46]), Some(3));
}

#[test]
fn start_page_opens_with_the_app_only() {
    let mut cfg = Config::default();
    cfg.feed.start_page = "subscriptions".into();
    let home = nested(&[2], "FEwhat_to_watch");
    let open = |is_start| mutate_outgoing_request("/youtubei/v1/streaming_browse", &home, &cfg, is_start);
    assert_eq!(open(true), Some(nested(&[2], "FEsubscriptions")));
    assert_eq!(open(false), None, "the user tapped on Home");
}

/// YouTube Music sometimes asks for its home page twice in a row when it opens, and shows the second answer.
#[test]
fn app_start_covers_requests_that_follow_at_once() {
    let session = crate::daemon::state::WatchSession::default();
    let opened = 1_800_000_000_000;
    let asked_at = |ms: u64| session.is_app_start(opened + ms);
    assert_eq!([0, 700, 2500, 6000].map(asked_at), [true, true, true, false]);
    assert!(!asked_at(35_000), "29 seconds later the app is still in use");
    assert!(asked_at(70_000));
}

#[test]
fn start_page_is_independent_per_app() {
    let (youtube, music) = (nested(&[2], "FEwhat_to_watch"), nested(&[2], "FEmusic_home"));
    let open = |cfg: &Config, home| {
        assert!(needs_outgoing_request_mutation(BROWSE, cfg));
        let edited = mutate_outgoing_request(BROWSE, home, cfg, true)?;
        text_at(&edited, &[2]).map(str::to_owned)
    };
    let mut cfg = Config::default();
    cfg.feed.start_page = "subscriptions".into();
    assert_eq!(open(&cfg, &youtube).as_deref(), Some("FEsubscriptions"));
    assert_eq!(open(&cfg, &music), None);

    let mut cfg = Config::default();
    let pages =
        [("explore", "FEmusic_explore"), ("library", "FEmusic_library_landing"), ("liked", "FEmusic_liked_videos")];
    for (page, id) in pages {
        cfg.set_dot_path("feed.music_start_page", page).unwrap();
        assert_eq!(open(&cfg, &music).as_deref(), Some(id));
        assert_eq!(open(&cfg, &youtube), None);
    }
    cfg.set_dot_path("feed.start_page", "history").unwrap();
    assert_eq!(open(&cfg, &youtube).as_deref(), Some("FEhistory"));
    assert_eq!(open(&cfg, &music).as_deref(), Some("FEmusic_liked_videos"));

    let mut wrong: Config = serde_json::from_str(r#"{"feed":{"music_start_page":"history"}}"#).unwrap();
    wrong.normalize();
    assert_eq!(wrong.feed.music_start_page, "home");
}

/// What the app tells a server that chooses the formats: even loudness (1.46), and what the user picked by hand:
/// the track (1.69) and the videos (17).
#[test]
fn server_is_asked_for_the_wanted_formats() {
    let request = |track: Option<&str>, videos: &[&str]| {
        let mut wishes = encode_fields(&[Field::varint(18, 908), Field::varint(46, 1)]);
        wishes.extend(track.map(|track| nested(&[69], track)).unwrap_or_default());
        let videos: Vec<u8> = videos.iter().flat_map(|name| nested(&[17], *name)).collect();
        [nested(&[1], wishes), nested(&[5], "stream-settings"), videos].concat()
    };
    let videos = vec![b"720p".to_vec(), b"480p".to_vec()];
    let wanted = Wanted { track: Some("en-US.4".into()), videos, ..Default::default() };
    let mut cfg = Config::default();

    let edited = choose_formats(&request(None, &[]), &cfg.playback, &wanted).unwrap();
    assert_eq!((text_at(&edited, &[1, 69]), number_at(&edited, &[1, 46])), (Some("en-US.4"), Some(0)));
    assert_eq!(number_at(&edited, &[1, 18]), Some(908), "the rest stays");
    assert!(["stream-settings", "720p", "480p"].iter().all(|text| has(&edited, text)));

    let by_hand = choose_formats(&request(Some("ar.3"), &["144p"]), &cfg.playback, &wanted).unwrap();
    assert_eq!((text_at(&by_hand, &[1, 69]), number_at(&by_hand, &[1, 46])), (Some("ar.3"), Some(0)));
    assert!(has(&by_hand, "144p") && !has(&by_hand, "720p"));

    cfg.playback.disable_drc_audio = false;
    assert_eq!(choose_formats(&request(None, &[]), &cfg.playback, &Wanted::default()), None);
}
