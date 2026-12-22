use super::support::*;
use crate::proto::{fields, find_path};

/// Edits a player response with some settings changed.
fn play(player: &[u8], change: impl FnOnce(&mut Config)) -> (Vec<u8>, MutationOutcome) {
    let mut cfg = Config::default();
    change(&mut cfg);
    mutate_player_response(player, &cfg, &Rules::default(), &ExternalEnrichment::default())
}

/// Edits a watch page with some settings changed.
fn watch(page: &[u8], change: impl FnOnce(&mut Config)) -> (Vec<u8>, MutationOutcome) {
    let mut cfg = Config::default();
    change(&mut cfg);
    mutate_watch_next(page, &cfg, &Rules::default(), &ExternalEnrichment::default())
}

#[test]
fn unwanted_video_formats_are_removed() {
    let format = |id, kind: &str, height| {
        let format =
            encode_fields(&[Field::varint(1, id), Field::borrowed(5, kind.as_bytes()), Field::varint(8, height)]);
        nested(&[4, 3], format)
    };
    let formats = [
        format(134, "video/mp4; codecs=\"avc1.4d401e\"", 360),
        format(247, "video/webm; codecs=\"vp9\"", 720),
        format(137, "video/mp4; codecs=\"avc1.640028\"", 1080),
    ];
    // All formats belong to one message.
    let streams =
        nested(&[4], formats.map(|format| field_at(&format, &[4]).unwrap().as_bytes().unwrap().to_vec()).concat());
    let (edited, _) = play(&streams, |cfg| (cfg.playback.disable_vp9, cfg.playback.min_video_height) = (true, 720));
    let left = decode_fields(field_at(&edited, &[4]).unwrap().as_bytes().unwrap()).unwrap().len();
    assert_eq!((left, number_at(&edited, &[4, 3, 1])), (1, Some(137)));
}

/// Sound in the original language with and without even loudness, and a dubbed version.
fn sounds() -> Vec<u8> {
    let sound = |track: &str, is_even: bool| {
        let mut format = [encode_fields(&[Field::varint(1, 251)]), nested(&[5], "audio/webm"), nested(&[28, 5], track)];
        if is_even {
            format[0].extend(encode_fields(&[Field::varint(49, 1)]));
        }
        nested(&[3], format.concat())
    };
    [sound("en-US.4", false), sound("en-US.4", true), sound("ar.3", false)].concat()
}

#[test]
fn unwanted_sound_is_removed() {
    let (edited, outcome) = play(&nested(&[4], sounds()), |_| ());
    assert_eq!(count(&edited, "audio/webm"), 1);
    assert!(has(&edited, "en-US.4") && number_at(&edited, &[4, 3, 49]).is_none());
    assert!(outcome.wanted.is_none());
}

/// The server may send any format that it knows of, and the app cannot play one that is missing from the list.
#[test]
fn formats_stay_in_the_list_when_the_server_chooses() {
    let video = |itag, height, codec: &str| {
        let numbers = [(1, itag), (8, height), (11, 1000 + itag)].map(|(field, number)| Field::varint(field, number));
        nested(&[3], [encode_fields(&numbers), nested(&[5], codec), nested(&[23], "tags")].concat())
    };
    let videos = [
        video(399, 1080, "video/mp4; codecs=\"av01\""),
        video(137, 1080, "video/mp4; codecs=\"avc1\""),
        video(136, 720, "video/mp4; codecs=\"avc1\""),
        video(135, 480, "video/mp4; codecs=\"avc1\""),
    ];
    let address = nested(&[15], "https://r1.googlevideo.com/videoplayback?expire=1&id=o-secret&sabr=1");
    let player = nested(&[4], [videos.concat(), sounds(), address].concat());
    let wanted = |change: fn(&mut Config)| {
        let (edited, outcome) = play(&player, change);
        assert!(!format!("{outcome:?}").contains("o-secret"), "people share the log");
        let wanted = outcome.wanted.expect("the server has to be asked");
        assert_eq!(wanted.stream, "o-secret");
        let itags: Vec<_> = wanted.videos.iter().map(|name| number_at(name, &[1]).unwrap()).collect();
        ((count(&edited, "video/mp4"), count(&edited, "audio/webm")), wanted, itags)
    };

    let (listed, usual, itags) = wanted(|_| ());
    assert_eq!((listed, usual.track.as_deref(), itags), ((4, 3), Some("en-US.4"), vec![]), "any video is fine");
    assert_eq!(wanted(|cfg| cfg.playback.force_original_audio = false).1.track, None);

    let (listed, limited, itags) = wanted(|cfg| {
        cfg.playback.disable_av1 = true;
        cfg.playback.min_video_height = 720;
    });
    assert_eq!((listed, itags), ((4, 3), vec![137, 136]));
    let name = [encode_fields(&[Field::varint(1, 137), Field::varint(2, 1137)]), nested(&[3], "tags")].concat();
    assert_eq!(limited.videos[0], name);

    let (listed, _, itags) = wanted(|cfg| cfg.playback.music_audio_only = true);
    assert_eq!((listed, itags), ((0, 3), vec![]), "without any video, the app asks for sound only");
}

/// The defaults hold the selected track (3) and how captions start (11): 1 is off, 3 is on.
#[test]
fn captions_follow_the_settings() {
    let track = |name: &str, language: &str| nested(&[1], [nested(&[3], name), nested(&[4], language)].concat());
    let dubbed = encode_fields(&[Field::varint(3, 0), Field::varint(6, 1), Field::varint(11, 3)]);
    let original = encode_fields(&[Field::varint(3, 0), Field::varint(6, 1), Field::varint(11, 1)]);
    let tracks = [track("a.ar", "ar"), track(".ar", "ar"), track(".en", "en")].concat();
    let captions = |defaults: &[u8], change: fn(&mut Config)| {
        let (edited, _) = play(&nested(&[10, 51621377], [&tracks, &*nested(&[2], defaults)].concat()), change);
        [3, 11].map(|field| number_at(&edited, &[10, 51621377, 2, field]))
    };
    for defaults in [dubbed, original] {
        let stopped = captions(&defaults, |cfg| cfg.playback.disable_auto_captions = true);
        assert_eq!(stopped, [Some(0), Some(1)], "the track stays selected for turning captions on by hand");
        let written_arabic = captions(&defaults, |cfg| cfg.playback.preferred_caption_lang = "ar".into());
        assert_eq!(written_arabic, [Some(1), Some(3)], "the generated track 0 is worse");
        let second_choice = captions(&defaults, |cfg| {
            cfg.playback.preferred_caption_lang = "fr".into();
            cfg.playback.secondary_caption_lang = "en".into();
        });
        assert_eq!(second_choice, [Some(2), Some(3)]);
    }
}

#[test]
fn daily_limit_stops_playback() {
    let player = [nested(&[2], encode_fields(&[Field::varint(1, 0)])), nested(&[4], "streams")].concat();
    let limit = ExternalEnrichment { daily_limit_blocked: Some((2, 2)), ..Default::default() };
    let (edited, _) = mutate_player_response(&player, &Config::default(), &Rules::default(), &limit);
    assert_eq!(number_at(&edited, &[2, 1]), Some(2), "cannot be played");
    assert_eq!(text_at(&edited, &[2, 2]), Some("Daily limit reached (2/2 videos) - Depurate"));
    assert!(!has(&edited, "streams"));
}

#[test]
fn still_watching_prompt_is_removed() {
    let prompt = [encode_fields(&[Field::varint(1, 1)]), nested(&[6, YOU_THERE], "continue-watching")].concat();
    let (edited, _) = mutate_heartbeat(&prompt, &Config::default(), &Rules::default());
    assert_eq!(number_at(&edited, &[1]), Some(1));
    assert!(!has(&edited, "continue-watching"));
}

#[test]
fn channel_watermark_goes_and_other_overlays_stay() {
    let player = |overlays: &[&str]| {
        let overlays = overlays.iter().flat_map(|&id| nested(&[2, 401855122, 2], id)).collect::<Vec<u8>>();
        nested(&[60, PLAYER_OVERLAY_LIST], overlays)
    };
    let (watermark, other) = ("player_overlay_featured_channel_watermark", "player_overlay_paid_content");
    let whole = player(&[watermark, other]);
    assert_eq!(play(&whole, |_| ()).0, whole);
    assert_eq!(play(&whole, |cfg| cfg.feed.hide_channel_watermark = true).0, player(&[other]));
}

#[test]
fn player_ads_and_overlays_are_removed() {
    let ads = encode_fields(&[
        Field::bytes(182822664, b"inserted-ads".to_vec()),
        Field::bytes(78958444, encode_fields(&[Field::varint(19, 1)])),
        Field::bytes(57825011, encode_fields(&[Field::varint(7, 2500)])),
    ]);
    let player = [nested(&[13, 49483894], "watermark"), nested(&[15], ads)].concat();
    let (edited, outcome) = play(&player, |cfg| {
        cfg.playback.playback_buffer_ms = 30_000;
        cfg.playback.disable_fullscreen_gestures = true;
        cfg.playback.feed_preview_controls = true;
        cfg.feed.hide_channel_watermark = true;
    });
    assert!(!has(&edited, "inserted-ads") && !has(&edited, "watermark"));
    assert_eq!(number_at(&edited, &[15, 78958444, 19]), Some(0), "no ad is loaded ahead");
    assert_eq!([7, 8].map(|field| number_at(&edited, &[15, 57825011, field])), [Some(10_000), Some(30_000)]);
    assert!(has_note(&outcome, "pr:no_fs_gestures") && has_note(&outcome, "pr:feed_preview_ctrl"));
}

#[test]
fn audio_only_plays_in_the_background() {
    let player = nested(&[2], encode_fields(&[Field::varint(1, 0)]));
    let allows = |mode: &str| {
        let change = |cfg: &mut Config| {
            cfg.playback.background_play = false;
            cfg.apply_mode(mode).unwrap();
        };
        has_note(&play(&player, change).1, "pr:bg_play")
    };
    assert!(allows("radio") && !allows("normal"));
}

const LIST: [u32; 4] = [7, WATCH_COLUMN, 2, PLAYLIST_PANEL];
const NEXT_VIDEO: [u32; 5] = [7, WATCH_COLUMN, 3, AUTOPLAY, 1];

/// A page with videos before and after the current one. The second set is for repeating one video.
fn watch_page() -> Vec<u8> {
    let videos = [(2, "next"), (3, "next-by-hand"), (4, "previous"), (5, "next-link"), (7, "previous-link")];
    let videos: Vec<u8> = videos.iter().flat_map(|&(number, text)| nested(&[number], text)).collect();
    let repeat = [encode_fields(&[Field::varint(1, 6)]), nested(&[5], "same-video")].concat();
    let sets = [nested(&[1], videos), nested(&[1], repeat)].concat();
    let countdown = nested(&[14, PLAYER_OVERLAYS, 4, AUTOPLAY_OVERLAY], "countdown");
    [nested(&[7, WATCH_COLUMN, 3, AUTOPLAY], sets), countdown].concat()
}

/// A list where the current video is number 3 of 9, and the second of the four that came along.
fn playlist(id: &str) -> Vec<u8> {
    let videos = ["second", "this", "fourth", "fifth"].map(|video| nested(&[2], video)).concat();
    let numbers = encode_fields(&[Field::varint(3, 2), Field::varint(6, 9), Field::varint(27, 1)]);
    [videos, numbers, nested(&[15], "more-songs"), nested(&[5], id)].concat()
}

fn videos_in(list: &[u8]) -> Vec<&str> {
    fields(list).filter(|f| f.number == 2).filter_map(|f| f.as_str()).collect()
}

/// What plays by itself (2 and 5), and what the buttons play (3 and 4).
fn next_video(page: &[u8]) -> [Option<&str>; 4] {
    [2, 5, 3, 4].map(|field| text_at(page, &[&NEXT_VIDEO[..], &[field]].concat()))
}

#[test]
fn autoplay_can_be_turned_off() {
    let (edited, _) = watch(&watch_page(), |cfg| cfg.playback.disable_autoplay = true);
    assert_eq!(next_video(&edited), [None, Some("same-video"), Some("next-by-hand"), Some("previous")]);
    assert!(!has(&edited, "countdown"));

    let (edited, _) = watch(&watch_page(), |cfg| cfg.feed.hide_autoplay_preview = true);
    assert_eq!(next_video(&edited)[0], Some("next"), "only the preview is hidden");
    assert!(!has(&edited, "countdown"));
}

#[test]
fn playlist_plays_backwards() {
    let reversed = |id| watch(&nested(&LIST, playlist(id)), |cfg| cfg.playback.reverse_playlist = true).0;
    let edited = reversed("PL12345");
    let list = find_path(&edited, &LIST).unwrap();
    assert_eq!(videos_in(list), ["fifth", "fourth", "this", "second"]);
    assert_eq!([3, 6, 27].map(|field| number_at(list, &[field])), [Some(6), Some(9), Some(2)]);
    assert!(!has(list, "more-songs"), "they would come after the wrong end");
    assert_eq!(reversed("RD12345"), nested(&LIST, playlist("RD12345")), "a mix has no order");
}

#[test]
fn mix_ends_at_the_limit() {
    let limited = |id: &str, limit| {
        let page = nested(&LIST, playlist(id));
        let (edited, _) = watch(&page, |cfg| cfg.playback.autoplay_mix_limit = limit);
        let list = find_path(&edited, &LIST).unwrap();
        (videos_in(list).join(" "), has(list, "more-songs"))
    };
    assert_eq!(limited("RD12345", 3), ("second this fourth".into(), false));
    assert_eq!(limited("RD12345", 1), ("second this".into(), false), "the current video stays");
    assert_eq!(limited("RD12345", 0), ("second this fourth fifth".into(), true));
    for playlist in ["PL12345", "RDCLAK5uy_hits"] {
        assert_eq!(limited(playlist, 1), ("second this fourth fifth".into(), true), "{playlist} is no endless mix");
    }
}

#[test]
fn song_is_not_followed_by_a_mix() {
    let queue = |id| {
        let songs = ["this", "similar", "another"].map(|song| nested(&[2], song)).concat();
        nested(&MUSIC_QUEUE, [songs, nested(&[15], "more-songs"), nested(&[5], id)].concat())
    };
    let no_mix = |id| {
        let (edited, _) = watch(&nested(&[7], queue(id)), |cfg| cfg.playback.music_no_auto_mix = true);
        let list = find_path(&edited, &[&[7], &MUSIC_QUEUE[..]].concat()).unwrap();
        (videos_in(list).join(" "), has(list, "more-songs"))
    };
    assert_eq!(no_mix("RDAMVM123456"), ("this".into(), false));
    for chosen in ["OLAK5uy_album", "RDTMAK5uy_my_mix"] {
        assert_eq!(no_mix(chosen), ("this similar another".into(), true), "{chosen} was asked for");
    }
}

#[test]
fn panels_do_not_open_by_themselves() {
    let state = encode_fields(&[Field::varint(6, 1), Field::varint(7, 2)]);
    let page = [nested(&[25, ENGAGEMENT_PANEL], state), nested(&[29, POPUP_ACTIONS[0]], "open-live-chat")].concat();
    let (edited, _) = watch(&page, |cfg| cfg.playback.disable_popup_panels = true);
    assert_eq!([6, 7].map(|field| number_at(&edited, &[25, ENGAGEMENT_PANEL, field])), [Some(1); 2]);
    assert!(!has(&edited, "open-live-chat"));

    let (edited, _) = watch(&nested(&[25], "live-chat-item-section|PAchat"), |cfg| cfg.feed.hide_live_chat = true);
    assert!(edited.is_empty());
}

#[test]
fn action_buttons_are_hidden() {
    let icon = |name: &str| nested(&[10], name);
    let buttons = [
        icon("like_button_keep"),
        nested(&[10, 490025863], "clip"),
        nested(&[10, 33561776], "download"),
        nested(&[10, 484598023], "save"),
        icon("yt_outline_youtube_shorts_plus"),
        icon("yt_outline_experimental_dollar_sign_heart"),
        icon("yt_outline_experimental_share"),
        icon("PAyouchat yt_fill_experimental_spark"),
    ];
    let mut cfg = Config::default();
    let page =
        |path: &[u32], buttons: &[Vec<u8>]| nested(path, [repeated(1, buttons), nested(&[6], "subscribe")].concat());
    let feed = &mut cfg.feed;
    for option in [
        &mut feed.hide_action_clip,
        &mut feed.hide_action_download,
        &mut feed.hide_action_save,
        &mut feed.hide_action_remix,
        &mut feed.hide_action_thanks,
        &mut feed.hide_action_share,
        &mut feed.hide_action_ask,
    ] {
        *option = true;
    }
    let layouts: [&[u32]; 3] =
        [&[216561405, LOCKUP, 1, 2185], &[216561405, 389155117, 17], &[216561405, 389155117, 18, 37057]];
    for path in layouts {
        let page = |buttons| page(path, buttons);
        assert_eq!(hide_action_buttons(&page(&buttons), &Config::default()), None);
        assert_eq!(hide_action_buttons(&page(&buttons), &cfg), Some(page(&buttons[..1])), "{path:?}");
    }
}

/// In fullscreen the buttons are listed once more, and again in the menu of the last one.
#[test]
fn action_buttons_are_hidden_in_fullscreen_too() {
    let page = |buttons: &[&[u8]], menu: &[(u32, &str)]| {
        let menu: Vec<u8> = menu.iter().flat_map(|&(kind, icon)| nested(&[kind], icon)).collect();
        let menu = nested(&[MENU_BUTTON], menu);
        let slots: Vec<u8> = buttons.iter().chain([&&menu[..]]).flat_map(|&button| nested(&[10, 15], button)).collect();
        let bar = [37, ELEMENT, 172660663, 1, 168777401, 5, FULLSCREEN_BAR];
        nested(&[14, PLAYER_OVERLAYS], nested(&bar, slots))
    };
    let (like, save) = (nested(&[1], "like"), nested(&[484598023], "save"));
    let share = nested(&[4], "yt_outline_experimental_share_black");
    let (dots, report) = ((1, "yt_outline_overflow"), (2, "yt_outline_flag"));
    let whole = page(
        &[&like, &save, &share],
        &[dots, (2, "yt_outline_experimental_remix_black"), report, (3, "yt_outline_experimental_share_black")],
    );
    let hide = |cfg: &mut Config| {
        let feed = &mut cfg.feed;
        (feed.hide_action_save, feed.hide_action_share, feed.hide_action_remix) = (true, true, true);
    };
    assert_eq!(watch(&whole, |_| ()).0, whole);
    assert_eq!(watch(&whole, hide).0, page(&[&like], &[dots, report]));
}

#[test]
fn comments_and_related_videos_stay_hidden_in_fullscreen() {
    let page = |parts: &[&[u8]]| {
        let bar = [37, ELEMENT, 172660663, 1, 168777401, 5, FULLSCREEN_BAR];
        nested(&[14, PLAYER_OVERLAYS], nested(&bar, parts.concat()))
    };
    let like = nested(&[10, 15, 1], "like");
    let comments = nested(&[10, 15, 4], "comment-item-section");
    let more_videos = nested(&[8, 1], "More videos");
    let whole = page(&[&more_videos, &like, &comments]);
    assert_eq!(watch(&whole, |_| ()).0, whole);
    assert_eq!(watch(&whole, |cfg| cfg.feed.hide_comments = true).0, page(&[&more_videos, &like]));
    assert_eq!(watch(&whole, |cfg| cfg.feed.hide_related_videos = true).0, page(&[&like, &comments]));
    assert_eq!(watch(&whole, |cfg| cfg.feed.focus_mode = true).0, page(&[&like, &comments]));
}

/// The cards under the video name their kind twice: in the tab (1) and in the card itself (2).
#[test]
fn cards_under_the_video_are_hidden_one_by_one() {
    let (comments, ask, live_chat, membership) = (1, 3, 4, 24);
    let cards = |kinds: &[u64]| {
        let tabs = kinds.iter().map(|&kind| nested(&[1], encode_fields(&[Field::varint(7, kind)])));
        let cards = kinds.iter().map(|&kind| nested(&[2], encode_fields(&[Field::varint(15, kind)])));
        nested(&[7, ITEM_SECTION, 1, ELEMENT, 408379376, 1], tabs.chain(cards).collect::<Vec<_>>().concat())
    };
    let page = cards(&[comments, membership, ask]);
    assert_eq!(watch(&page, |cfg| cfg.feed.hide_join_button = true).0, cards(&[comments, ask]));
    assert_eq!(watch(&page, |cfg| cfg.feed.hide_action_ask = true).0, cards(&[comments, membership]));
    assert_eq!(watch(&page, |_| ()).0, page);
    let live_page = cards(&[live_chat, membership]);
    assert_eq!(watch(&live_page, |cfg| cfg.feed.hide_live_chat = true).0, cards(&[membership]));
}

#[test]
fn description_is_cleaned_and_can_still_be_opened() {
    let panel = |sections: &[&str], ask: &[u8]| {
        let items: Vec<u8> = sections.iter().flat_map(|&text| nested(&[1], text)).collect();
        let id = nested(&[1], "video-description-ep-identifier");
        let sections = nested(&[3, SECTION_LIST, 1, ITEM_SECTION], items);
        nested(&[25, ENGAGEMENT_PANEL], [id, sections, ask.to_vec()].concat())
    };
    let ask = nested(&[10, 260791572, 1], "PAyouchat|input_composer_button.e");
    let [text, transcript, cards] = ["description_rich_text_list.e", "transcript_section.e", "infocards_section.e"];
    let page = panel(&[text, transcript, cards], &ask);
    let edited = |change: fn(&mut Config)| watch(&page, change).0;
    assert_eq!(edited(|cfg| cfg.feed.hide_info_cards = false), page);
    assert_eq!(edited(|_| ()), panel(&[text, transcript], &ask));
    assert_eq!(edited(|cfg| cfg.feed.hide_action_ask = true), panel(&[text, transcript], &[]));
    assert_eq!(edited(|cfg| cfg.feed.hide_description_clutter = true), panel(&[text], &[]));
    let chat = nested(&[25, ENGAGEMENT_PANEL, 1], "PAyouchat");
    assert_eq!(watch(&chat, |cfg| cfg.feed.hide_action_ask = true).0, b"");
}

#[test]
fn join_button_goes_and_subscribe_stays() {
    let join = nested(&[302542834, 1, 461054335, 30], "sponsorships-button");
    let row = |buttons: &[(u32, &[u8])]| buttons.iter().flat_map(|&(num, b)| nested(&[num], b)).collect::<Vec<_>>();
    let watch_page = |row| nested(&[7, 216561405, 1, ELEMENT, 391108665, 9, 1107], row);
    let page = watch_page(row(&[(23, &join), (24, b"subscribe")]));
    assert_eq!(watch(&page, |_| ()).0, page);
    let (edited, _) = watch(&page, |cfg| cfg.feed.hide_join_button = true);
    assert_eq!(edited, watch_page(row(&[(24, b"subscribe")])));

    let channel_page = |row| nested(&[13, 509923604, 2, ELEMENT, LOCKUP, 1, 508686415, 5, 1610], row);
    let page = channel_page(row(&[(1, b"subscribe"), (2, &join)]));
    let mut cfg = Config::default();
    cfg.feed.hide_join_button = true;
    let (edited, _) = mutate_browse(&page, &cfg, &Rules::default());
    assert_eq!(edited, channel_page(row(&[(1, b"subscribe")])));
}

#[test]
fn dislikes_and_large_numbers_are_short() {
    assert_eq!([950, 1_200, 34_000_000].map(format_compact_count), ["950", "1.2K", "34M"]);
}
