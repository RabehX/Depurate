use super::support::*;
use crate::http_client::SharedHttpClient;
use crate::metadata::MetadataResolver;

fn with(change: impl FnOnce(&mut Config)) -> Config {
    let mut cfg = Config::default();
    change(&mut cfg);
    cfg
}

/// Only this option is on.
fn only(change: impl FnOnce(&mut Config)) -> Config {
    let mut cfg = all_switches(false);
    change(&mut cfg);
    cfg
}

fn browse(buf: &[u8], cfg: &Config) -> (Vec<u8>, MutationOutcome) {
    mutate_browse(buf, cfg, &Rules::default())
}

fn watch(page: &[u8], cfg: &Config) -> (Vec<u8>, MutationOutcome) {
    mutate_watch_next(page, cfg, &Rules::default(), &ExternalEnrichment::default())
}

#[test]
fn tabs_are_hidden_but_one_stays() {
    let guide =
        |tabs: &[&str]| nested(&[4, 117866661], tabs.iter().flat_map(|&tab| nested(&[1], tab)).collect::<Vec<u8>>());
    let cfg = with(|cfg| {
        cfg.feed.hide_shorts_tab = true;
        cfg.feed.hide_create_button = true;
        cfg.feed.hide_subscriptions_tab = true;
        cfg.feed.hide_you_tab = true;
        cfg.feed.hide_music_samples_tab = true;
        cfg.feed.hide_music_explore_tab = true;
        cfg.feed.hide_music_upgrade_tab = true;
    });
    let edit = |tabs: &[&str]| mutate_guide(&guide(tabs), &cfg, &Rules::default());
    let youtube = ["FEwhat_to_watch", "FEshorts", "FEuploads", "FEsubscriptions", "FElibrary"];
    let (edited, outcome) = edit(&youtube);
    assert_eq!((edited, outcome.shorts_filtered), (guide(&["FEwhat_to_watch"]), 1));
    let music = ["FEmusic_home", "FEmusic_immersive", "FEmusic_explore", "SPunlimited"];
    assert_eq!(edit(&music).0, guide(&["FEmusic_home"]));
    assert_eq!(edit(&["FEshorts", "FEuploads"]).0, guide(&["FEshorts"]));
}

#[test]
fn focus_mode_hides_shorts() {
    let mut cfg = all_switches(false);
    let (guide, page) = (guide_with_shorts(), feed(&[card("shorts_shelf.eml|padding"), card("lockup.eml|video")]));
    let shorts_left = |cfg: &Config| {
        let guide = mutate_guide(&guide, cfg, &Rules::default()).0;
        [has(&guide, "FEshorts"), has(&browse(&page, cfg).0, "shorts_shelf")]
    };
    assert_eq!(shorts_left(&cfg), [true; 2]);
    cfg.apply_mode("focus").unwrap();
    assert_eq!(shorts_left(&cfg), [false; 2]);
}

/// The app would otherwise load page after page of an empty feed.
#[test]
fn focus_mode_ends_the_home_page() {
    let mut cfg = all_switches(false);
    let header = nested(&[6, FILTER_CHIPS, 1, 91394224], "Music");
    let videos = nested(&[1, ITEM_SECTION, 1], card("lockup.eml-fe|video"));
    let page = |name: &str, list: &[&[u8]]| [nested(&[7], name), nested(&[9, SECTION_LIST], list.concat())].concat();
    let next = nested(&[2, 52047593, 1], "next page");
    let home = page("FEwhat_to_watch", &[&header, &videos, &next]);
    assert_eq!(browse(&home, &cfg).0, home);
    cfg.apply_mode("focus").unwrap();
    assert_eq!(browse(&home, &cfg).0, page("FEwhat_to_watch", &[&header]));
    let subscriptions = page("FEsubscriptions", &[&header, &videos, &next]);
    assert_eq!(browse(&subscriptions, &cfg).0, subscriptions);
}

/// Every option removes its own cards, leaves everything else alone, and does nothing when it is off.
#[test]
fn cards_are_removed_by_their_option() {
    type Turn = fn(&mut Config);
    let options: [(Turn, &[&str]); 14] = [
        (
            |cfg| cfg.feed.hide_feed_ads = true,
            &[
                "ad_badge.eml-fe|123",
                "video_display_button_group_layout.eml-fe|123",
                "carousel_ad.eml-fe|999",
                "landscape_image_layout.eml-fe|promo",
                "card https://tpc.googlesyndication.com/simgad/9876543210",
            ],
        ),
        (
            |cfg| cfg.feed.hide_premium_promos = true,
            &["lockup.eml-fe|x https://www.gstatic.com/youtube/img/promos/grow.png SPunlimited"],
        ),
        (
            |cfg| cfg.feed.hide_shorts_shelves = true,
            &[
                "shorts_lockup_view_model.eml-fe|s1",
                "compact_video.eml-fe|x https://i.ytimg.com/vi/abc12345678/oar2.jpg",
            ],
        ),
        (|cfg| cfg.feed.hide_playables = true, &["mini_game_card.eml-fe|1"]),
        (|cfg| cfg.feed.hide_community_posts = true, &["poll_post_root.eml-fe|1"]),
        (|cfg| cfg.feed.hide_mixes = true, &["lockup.eml-fe|mix ?list=RD12345"]),
        (|cfg| cfg.feed.hide_members_only = true, &["lockup.eml-fe|x yt_fill_memberships_black"]),
        (|cfg| cfg.feed.hide_merch_shopping = true, &["donation_shelf.eml"]),
        (|cfg| cfg.feed.hide_info_panels = true, &["medical_panel.eml"]),
        (|cfg| cfg.feed.hide_filter_bar = true, &["subscriptions_chip_bar.eml"]),
        (|cfg| cfg.feed.hide_live_streams = true, &["lockup.e|yt_outline_live_black"]),
        (|cfg| cfg.feed.hide_music_shelves = true, &["music_speed_dial_shelf.e"]),
        (|cfg| cfg.feed.custom_filters = vec!["custom_noise_widget.eml".into()], &["custom_noise_widget.eml"]),
        (|cfg| cfg.feed.blocked_keywords = vec!["clickbait".into()], &["lockup.eml-fe|100% CLICKBAIT drama"]),
    ];
    let normal = [
        "lockup.eml-fe|a video https://ad.doubleclick.net/ddm/activity/foo /mqdefault.jpg",
        "comment_thread.eml-fe|a comment about a product_item",
        "statement_banner.eml-fe|holiday drawing EgliaWd5b29kbGU",
    ];
    let removed: Vec<&str> = options.iter().flat_map(|(_, texts)| *texts).copied().collect();
    let page = feed(&[&normal[..], &removed].concat().iter().map(|&text| card(text)).collect::<Vec<_>>());
    assert_eq!(browse(&page, &all_switches(false)).0, page);
    for (turn_on, own) in options {
        let (edited, _) = browse(&page, &only(turn_on));
        for text in &normal {
            assert!(has(&edited, text), "{own:?} removed {text}");
        }
        for text in &removed {
            assert_eq!(has(&edited, text), !own.contains(text), "{own:?} and {text}");
        }
    }
}

/// The bar sits in the header (6) of the list, in one form on the home page and in another on Subscriptions.
/// Newer versions of YouTube get Shorts together with the player, or in advance for the next swipe.
#[test]
fn the_shorts_player_is_cleaned() {
    let rows = |column: &[u32], ids: &[&str]| {
        let rows: Vec<u8> = ids.iter().flat_map(|&id| nested(&[1, 1, 461054335, 17], id)).collect();
        nested(column, rows)
    };
    let short = |links: &[&str], buttons: &[&str], bar: &[u8]| {
        let columns = [rows(&[1, 1198], links), rows(&[3, 1092], buttons)].concat();
        let overlay = nested(&[3, 139970731, 61, ELEMENT, 172660663, 1, 168777401, 5, LOCKUP, 1, 2041], columns);
        [overlay, nested(&[19], "id.reel_remix_button"), bar.to_vec()].concat()
    };
    let bar = nested(&[30, ELEMENT], "participation_bar.eml-vm|1");
    let full = short(&["title", "id.reel_multi_format_link"], &["id.reel_like_button", "id.reel_remix_button"], &bar);
    let clean = short(&["title"], &["id.reel_like_button"], &[]);
    let (off, on) = (all_switches(false), only(|cfg| cfg.feed.hide_shorts_clutter = true));
    type Edit = fn(&[u8], &Config) -> Vec<u8>;
    let places: [(&[u32], Edit); 3] = [
        (&[], |page, cfg| mutate_reel_item_watch(page, cfg, &Rules::default(), &ExternalEnrichment::default()).0),
        (&[1, 9], |page, cfg| mutate_get_watch(page, cfg, &Rules::default(), &ExternalEnrichment::default()).0),
        (&[2, 1, REEL_WATCH_ENDPOINT, 44, 2], |page, cfg| mutate_reel_watch_sequence(page, cfg, &Rules::default()).0),
    ];
    for (place, edit) in places {
        assert_eq!(edit(&nested(place, full.clone()), &off), nested(place, full.clone()), "{place:?}");
        assert_eq!(edit(&nested(place, full.clone()), &on), nested(place, clean.clone()), "{place:?}");
    }
}

#[test]
fn filter_bar_is_hidden() {
    let videos = nested(&[1, ITEM_SECTION, 1], card("lockup.eml-fe|video"));
    let bars = [
        nested(&[6, FILTER_CHIPS, 1, 91394224], "Music"),
        nested(&[6, 256220752, 4], card("subscriptions_chip_bar.eml-vm|1")),
    ];
    let page = |header: &[u8]| nested(&[9, SECTION_LIST], [header, &videos].concat());
    for bar in bars {
        assert_eq!(browse(&page(&bar), &all_switches(false)).0, page(&bar));
        assert_eq!(browse(&page(&bar), &only(|cfg| cfg.feed.hide_filter_bar = true)).0, page(&[]));
    }
}

#[test]
fn removed_cards_are_counted_and_empty_sections_go() {
    let section = |cards: &[Vec<u8>]| nested(&[ITEM_SECTION], repeated(1, cards));
    let ad = card("carousel_ad.eml-fe|999");
    let video = card("lockup.eml-fe|video");
    let short = card("shorts_lockup_view_model.eml-fe|s1");
    let sections = [section(&[ad.clone(), video.clone(), short]), section(&[ad])];
    let (edited, outcome) = browse(&nested(&[SECTION_LIST], repeated(1, &sections)), &Config::default());
    assert_eq!(edited, feed(&[video]));
    assert_eq!((outcome.ads_blocked, outcome.shorts_filtered), (2, 1));
}

/// Pulling down to refresh and scrolling on use other wrappers. Templates and headers stay.
#[test]
fn refreshed_and_later_pages_are_filtered() {
    let video_in_context = |text: &str| nested(&[1, VIDEO_IN_CONTEXT, ELEMENT], text);
    let refreshed = [
        video_in_context("landscape_image_layout.eml-fe|promo"),
        video_in_context("shorts_lockup_view_model.eml-fe|s1"),
        video_in_context("video_lockup_with_attachment.eml-fe|video 1"),
    ];
    let appended = repeated(1, &[card("promoted_video.eml-fe|ad"), card("lockup.eml-fe|video 2")]);
    let part = [
        nested(&[1], "context_masthead"),
        nested(&[13, 1, ELEMENT], "home_masthead.eml-fe|banner"),
        nested(&[15, 196607391], refreshed.concat()),
        nested(&[20, 193948706, 1, ITEM_SECTION], appended),
        nested(&[777, 1], "template:home_masthead.eml-fe|def"),
    ];
    let (edited, outcome) =
        mutate_streaming_browse(&nested(&[1], part.concat()), &Config::default(), &Rules::default());
    let left = [
        nested(&[1], "context_masthead"),
        nested(&[15, 196607391], refreshed[2].as_slice()),
        nested(&[20, 193948706, 1, ITEM_SECTION, 1], card("lockup.eml-fe|video 2")),
        nested(&[777, 1], "template:home_masthead.eml-fe|def"),
    ];
    for part in &left {
        assert!(contains_bytes(&edited, part), "{part:?}\nmissing in\n{edited:?}");
    }
    assert!(!has(&edited, "banner") && !has(&edited, "promo") && !has(&edited, "shorts_"));
    assert_eq!((outcome.ads_blocked, outcome.shorts_filtered), (3, 1));

    let big_ad = ["video_display_button_group_layout.eml-fe|", &"A".repeat(590_000)].concat();
    let sections = [nested(&[ITEM_SECTION, 1], card(big_ad)), nested(&[ITEM_SECTION, 1], card("lockup.eml-fe|video"))];
    let page = |sections: &[Vec<u8>]| nested(&[1, 10, SECTION_LIST, 32, 1, 6], repeated(1, sections));
    let (edited, _) = mutate_streaming_browse(&page(&sections), &Config::default(), &Rules::default());
    assert_eq!(edited, page(&sections[1..]));
}

#[test]
fn watch_page_ads_are_removed() {
    let ad = card("video_display_button_group_layout.eml Sponsored https://www.googleadservices.com/pagead/aclk");
    let video = card("video_lockup_with_attachment.eml a video");
    let section = nested(&[SECTION_LIST, 1, ITEM_SECTION], repeated(1, &[ad.clone(), video.clone()]));
    let overlay = [nested(&[AD_OVERLAY], "pagead/aclk"), nested(&[PLAYER_OVERLAYS], "controls")].concat();
    let page = [
        nested(&[8], [nested(&[AD_SLOT], "ad slot"), section].concat()),
        nested(&[14], overlay),
        nested(&[53, AD_SLOT], "ad slot"),
    ];
    let (edited, outcome) = watch(&page.concat(), &Config::default());
    let left = [nested(&[8], feed(std::slice::from_ref(&video))), nested(&[14, PLAYER_OVERLAYS], "controls")];
    assert_eq!(edited, left.concat());
    assert!(outcome.ads_blocked >= 3);

    let end_screen = |items: &[Vec<u8>]| nested(&[14, PLAYER_OVERLAYS, 3], repeated(2, items));
    let next = card("related_watch_next_end_screen.eml-fe|next");
    let cfg = with(|cfg| cfg.feed.hide_endscreen_cards = false);
    assert_eq!(watch(&end_screen(&[ad.clone(), next.clone()]), &cfg).0, end_screen(&[next]));

    for list in [10, 19] {
        let more = |items: &[Vec<u8>]| nested(&[list, 193948706], repeated(1, items));
        let ads = [nested(&[AD_SLOT_848], "ad"), ad.clone(), video.clone()];
        let (edited, outcome) = watch(&more(&ads), &Config::default());
        assert_eq!((edited, outcome.ads_blocked), (more(&ads[2..]), 2));
    }
}

/// Tablets show related videos in a grid. Only the ad inside goes, and a grid of Shorts goes as a whole.
#[test]
fn tablet_grids_are_filtered() {
    let grid = |cards: &[Vec<u8>], rest: &[u8]| {
        nested(&[1, 51845067, 5, SHELF_GRID], [&repeated(1, cards)[..], rest].concat())
    };
    let page = |grids: &[Vec<u8>]| nested(&[7, WATCH_COLUMN, 1, SECTION_LIST], grids.concat());
    let cards = [
        card("1video_display_full_layout.eml-vm Sponsored"),
        card("4video_lockup_with_attachment.eml-vm video 1"),
        card("4video_lockup_with_attachment.eml-vm video 2"),
    ];
    let next_page = nested(&[4], "next page");
    let shorts = grid(&[card("shorts_lockup_view_model.eml")], &[]);
    let (edited, outcome) = watch(&page(&[grid(&cards, &next_page), shorts]), &Config::default());
    assert_eq!(edited, page(&[grid(&cards[1..], &next_page)]));
    assert_eq!((outcome.ads_blocked, outcome.shorts_filtered), (1, 1));
}

#[test]
fn ads_between_shorts_are_removed() {
    let promo = nested(&[1, REEL_WATCH_ENDPOINT, 22, 174116574, 1, REEL_PROMO_COMMAND], "promo");
    let entries = [
        nested(&[2, AD_SLOT], "ad"),
        nested(&[2, 1], "reel_watch_follow_up_survey"),
        nested(&[4], promo),
        nested(&[2, 1], "a short"),
    ];
    let (edited, outcome) = mutate_reel_watch_sequence(&entries.concat(), &Config::default(), &Rules::default());
    assert_eq!((edited, outcome.ads_blocked), (entries[3].clone(), 3));
}

#[test]
fn shorts_open_in_the_normal_player() {
    let short = [nested(&[1], "dQw4w9WgXcQ"), encode_fields(&[Field::varint(31, 2)])].concat();
    let command = [nested(&[2], "tracking"), nested(&[REEL_WATCH_ENDPOINT], short), nested(&[ONESIE], "initplayback")];
    let expected = [nested(&[2], "tracking"), nested(&[WATCH_ENDPOINT, 1], "dQw4w9WgXcQ")];
    let edited = open_shorts_in_player(&nested(&[COMMAND], command.concat()));
    assert_eq!(edited, Some((nested(&[COMMAND], expected.concat()), 1)));
}

#[test]
fn live_avatars_open_the_channel() {
    let channel = "UCX6OQ3DkcsbYNE6H8uQQuVA";
    let tap = nested(&[997, 3, 3, COMMAND, WATCH_ENDPOINT, 1], "live1234567");
    let avatar = nested(&[DECORATED_AVATAR], [nested(&[16], "LIVE"), tap].concat());
    let card = [nested(&[1, BROWSE_ENDPOINT, 2], channel), avatar].concat();
    let edited = open_live_avatar_channels(&card).unwrap();
    assert!(!has(&edited, "live1234567"));
    assert_eq!(count(&edited, channel), 2);
}

/// These responses start the video before it can be edited, so the app has to ask in the normal way.
#[test]
fn links_do_not_carry_an_early_video_start() {
    let video = nested(&[1], "9bZkp7q19f0");
    let onesie = nested(&[ONESIE, 1], "https://rr1---sn-test.googlevideo.com/initplayback?source=youtube");
    let answer = |endpoint: Vec<u8>| nested(&[2, WATCH_ENDPOINT], endpoint);
    let edit = |cfg: &Config| {
        let page = answer([video.clone(), onesie.clone()].concat());
        mutate_resolve_url(&page, cfg, &Rules::default(), &ExternalEnrichment::default())
    };
    let (edited, outcome) = edit(&Config::default());
    assert_eq!((edited, outcome.onesie_stripped), (answer(video.clone()), 1));
    assert!(!edit(&all_switches(false)).1.mutated, "nothing is edited, so nothing is slowed down");
}

#[test]
fn numbers_are_found_in_raw_bytes() {
    for (number, tag) in [
        (ONESIE, ONESIE_EXT_TAG),
        (AD_SLOT, AD_SLOT_TAG),
        (AD_SLOT_848, AD_SLOT_848_TAG),
        (REEL_WATCH_ENDPOINT, REEL_WATCH_EP_TAG),
        (DECORATED_AVATAR, DECORATED_AVATAR_TAG),
        (YOU_THERE, YOU_THERE_TAG),
        (BADGE, BADGE_VM_TAG),
        (BROWSE_ENDPOINT, BROWSE_EP_TAG),
        (WATCH_ENDPOINT, WATCH_EP_TAG),
        (METADATA_ROWS, METADATA_ROWS_TAG),
        (MUSIC_ROW, MUSIC_ROW_TAG),
        (MENU_HEADER, MENU_HEADER_TAG),
    ] {
        assert_eq!(crate::proto::bytes_tag(number), tag, "{number}");
    }
}

#[test]
fn listed_channels_and_artists_are_removed() {
    let ai = list_of(&AISLIST, "! comment\nUC1234567890123456789012\n@AISlopChannel\n");
    let artists = list_of(&AI_ARTISTS, "artist,id\nVelvet Sundown,2AsPw\n\"Sun, Dawn\",3rGTx\n");
    assert_eq!((ai.len(), artists.len()), (2, 3), "the title of the column counts as a name");
    // The way YouTube Music shows a song, an album or an artist.
    let music = |title: &str, line: &str, page: &str| {
        let header = [nested(&[1, 1], title), nested(&[3, 1], line)].concat();
        let row = [nested(&[2], title), nested(&[4, COMMAND, BROWSE_ENDPOINT, 2], page)].concat();
        card([nested(&[5, MUSIC_ROW, 1], row), nested(&[7, LOCKUP, 1, MENU_HEADER], header)].concat())
    };
    let cards = [
        card(nested(&[BROWSE_ENDPOINT, 2], "UC1234567890123456789012")),
        card(nested(&[BROWSE_ENDPOINT, 4], "/@aislopchannel")),
        music("Dust on the Wind", "Velvet Sundown • 1.6M plays", "MPREb_1"),
        music("Morning", "Sun, Dawn", "MPREb_2"),
        music("velvet sundown", "11.6K subscribers", "UC0000000000000000000000"),
        card("lockup.eml-fe|only mentions UC1234567890123456789012"),
        card(nested(&[1], "Velvet Sundown")),
        music("Velvet Sundown", "Khaled • 1996", "MPREb_3"),
    ];
    let cfg = with(|cfg| (cfg.integrations.ai_channel_filter, cfg.integrations.ai_artist_filter) = (true, true));
    let lookups = Lookups { aislist: Some(&ai), ai_artists: Some(&artists), metadata: None };
    let enr = ExternalEnrichment::default();
    let (edited, outcome) = edit_with("/youtubei/v1/browse", &feed(&cards), &cfg, &Rules::default(), &enr, lookups);
    assert_eq!((edited, outcome.ai_channels_filtered), (feed(&cards[5..]), 5));
}

#[test]
fn handles_are_replaced_by_names() {
    let names = MetadataResolver::new(SharedHttpClient::new());
    names.remember_name("@rabehx", "RabehX Dev");
    let cfg = with(|cfg| cfg.integrations.return_youtube_username = "name_and_handle".into());
    let comments = nested(&[19], [nested(&[1], "@rabehx"), nested(&[2], "@unknown_user_99")].concat());
    let lookups = Lookups { metadata: Some(&names), ..Default::default() };
    let enr = ExternalEnrichment::default();
    let (edited, outcome) = edit_with("/youtubei/v1/next", &comments, &cfg, &Rules::default(), &enr, lookups);
    assert_eq!(text_at(&edited, &[19, 1]), Some("RabehX Dev (@rabehx)"));
    assert_eq!(outcome.usernames_resolved, 1);
    assert_eq!(outcome.uncached.handles, ["@unknown_user_99"], "to look up");

    // Newer versions of YouTube keep comments among the framework updates, where replies use the handle too.
    let comment = |name: &str| {
        let author = [nested(&[1], "UC1234567890123456789012"), nested(&[2], name)].concat();
        let reply = nested(&[79, 39, 437811886, 3], "@rabehx");
        nested(&[FRAMEWORK_UPDATES, 1, 1, 3], [nested(&[40, 3], author), reply].concat())
    };
    let (edited, outcome) = edit_with("/youtubei/v1/next", &comment("@rabehx"), &cfg, &Rules::default(), &enr, lookups);
    assert_eq!((edited, outcome.usernames_resolved), (comment("RabehX Dev (@rabehx)"), 1));
}

#[test]
fn watched_short_and_long_videos_are_removed() {
    let video = |duration: &str, watched: f32| {
        let progress = Field { number: 5, value: crate::proto::WireValue::Fixed32(watched.to_le_bytes()) };
        let thumbnail = [nested(&[2], duration), encode_fields(&[progress])].concat();
        card(nested(&[172660663, 1, 168777401, 5, VIDEO, 18, 1, 1], thumbnail))
    };
    let cards = [video("12:30", 0.85), video("0:45", 0.0), video("2:15:00", 0.0), video("15:00", 0.1)];
    assert!((watch_progress_pct(&cards[0]).unwrap() - 85.0).abs() < 0.1);
    assert_eq!(video_duration_secs(&cards[0]), Some(750));
    let cfg = with(|cfg| {
        cfg.feed.hide_watched_threshold = 80;
        (cfg.feed.min_video_duration_min, cfg.feed.max_video_duration_min) = (5, 60);
    });
    assert_eq!(browse(&feed(&cards), &cfg).0, feed(&cards[3..]));

    assert_eq!(parse_duration("1:02:05"), Some(3725));
    assert_eq!(["4K", "1:75", "LIVE", ""].map(parse_duration), [None; 4]);
}

/// Product labels go from a video, also in languages where only their type gives them away.
#[test]
fn shopping_labels_are_removed_from_videos() {
    let label = |text: &str, kind: u64| {
        let kind = nested(&[4], encode_fields(&[Field::varint(2, kind)]));
        nested(&[2, BADGE], [nested(&[1], text), kind].concat())
    };
    let plain = |text: &str| nested(&[2, BADGE, 1], text);
    let bag = nested(&[2, BADGE, 7], "yt_outline_experimental_bag_black_24");
    let rows = [
        nested(&[1], plain("Channel 1.4M views")),
        nested(&[1], [bag, label("Earns commission", 340493)].concat()),
        nested(&[1], label("produits affilies", 340494)),
        nested(&[1], [plain("4K HDR"), label("Verdiener", 340493)].concat()),
    ];
    let video = |rows: Vec<u8>, drawer: Vec<u8>| {
        let video = [nested(&[18, 1, 21, 8178, 3, METADATA_ROWS], rows), drawer].concat();
        let wrapped = nested(&[172660663, 1, 168777401, 5, VIDEO], video);
        feed(&[card([wrapped, nested(&[1], "video_lockup_with_attachment.eml-vm")].concat())])
    };
    let products = "styled_product_carousel_item.eml-vm https://encrypted-tbn0.gstatic.com/shopping?q=abc";
    let page = video(rows.concat(), nested(&[33], products));
    let left = [rows[0].clone(), nested(&[1], plain("4K HDR"))].concat();
    let shopping_only = only(|cfg| cfg.feed.hide_merch_shopping = true);
    assert_eq!(browse(&page, &shopping_only).0, video(left, vec![]));
    assert_eq!(browse(&page, &all_switches(false)).0, page);
}

/// YouTube Music keeps its home page for a while, and would not ask for the start page before that is over.
#[test]
fn music_home_page_is_not_kept_when_another_page_comes_first() {
    let page = |id: &str, seconds: u64| {
        let context = [nested(&[6, 2, 2], id), encode_fields(&[Field::varint(7, seconds)])].concat();
        [nested(&[1], context), nested(&[9], "songs"), encode_fields(&[Field::varint(34, seconds)])].concat()
    };
    let mut cfg = all_switches(false);
    assert_eq!(browse(&page("FEmusic_home", 2774), &cfg).0, page("FEmusic_home", 2774));
    cfg.feed.music_start_page = "library".into();
    assert_eq!(browse(&page("FEmusic_home", 2774), &cfg).0, page("FEmusic_home", 0));
    assert_eq!(browse(&page("FEmusic_charts", 300), &cfg).0, page("FEmusic_charts", 300));
}

#[test]
fn music_premium_banners_are_removed() {
    let cards = [card("music_recap_banner.eml-fe|SPunlimited"), card("music_recap_banner.eml-fe|your year in music")];
    let mut cfg = all_switches(false);
    cfg.feed.hide_premium_promos = true;
    assert_eq!(browse(&feed(&cards), &cfg).0, feed(&cards[1..]));
}

/// On phones the home page has tabs of its own instead of a bar with filters.
#[test]
fn tabs_above_the_home_page_are_hidden() {
    let tab = |id: &str, page: &str| nested(&[1, 58174010], [nested(&[4], page), nested(&[16], id)].concat());
    let page = |tabs: &[&[u8]]| nested(&[1, 9, 58173949], tabs.concat());
    let home = tab("FEwhat_to_watch", "videos|FEsubscriptions");
    let subs = tab("ATTRIBUTE_FILTER_TYPE_BROWSE_ID_1", "FEsubscriptions");
    let music = tab("ATTRIBUTE_FILTER_TYPE_MUSIC", "FEmini_feed_what_to_watch");
    let all = page(&[&home, &subs, &music]);
    let edited = |page: &[u8], change: fn(&mut Config)| {
        let mut cfg = all_switches(false);
        change(&mut cfg);
        mutate_streaming_browse(page, &cfg, &Rules::default()).0
    };
    assert_eq!(edited(&all, |_| ()), all);
    assert_eq!(edited(&all, |cfg| cfg.feed.hide_subscriptions_tab = true), page(&[&home, &music]));
    assert_eq!(edited(&all, |cfg| cfg.feed.hide_filter_bar = true), page(&[&home]));
    let channel = page(&[&tab("UC1234567890123456789012", "home"), &tab("videos", "videos")]);
    assert_eq!(edited(&channel, |cfg| cfg.feed.hide_filter_bar = true), channel);
}

#[test]
fn links_lose_their_tracking() {
    let redirect = "https://www.youtube.com/redirect?event=x&q=https%3A%2F%2Fexample.com%2Fa%3Fb%3D1&v=1";
    assert_eq!(clean_url(redirect, true, true), "https://example.com/a?b=1");
    assert_eq!(clean_url(redirect, false, true), redirect);
    assert_eq!(
        clean_url("https://youtu.be/dQw4w9WgXcQ?si=abc&t=42#x", true, true),
        "https://youtu.be/dQw4w9WgXcQ?t=42#x"
    );
    let text = "See (https://youtu.be/a?si=1) and \"https://youtu.be/b?si=2\", ¿sí?";
    assert_eq!(clean_text_links(text, true, true), "See (https://youtu.be/a) and \"https://youtu.be/b\", ¿sí?");
    // This deep in YouTube 21.50.
    let menu = [7, 204158123, 352829283, 3, 1, 168777401, 5, 393920901, 1, 3, 382234775, 1, 382234581];
    let copy = [3, 204158123, 170382688, 1, 169495254, 90198251, 1];
    let panel = |url: &str| nested(&[&menu[..], &copy].concat(), url);
    let (edited, _) = mutate_share_panel(&panel("https://youtu.be/a?si=1"), &Config::default(), &Rules::default());
    assert_eq!(edited, panel("https://youtu.be/a"));
}

#[test]
fn pictures_come_from_other_addresses() {
    let still = nested(&[1], "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg?sqp=123");
    let avatar = nested(&[2], "https://yt3.ggpht.com/ytc/avatar123=s88-c-k-c0x00ffffff-no-rj");
    let page = [still.clone(), avatar.clone()].concat();
    let with_still =
        |mode| use_dearrow_thumbnails(&page, mode).map(|(page, _)| text_at(&page, &[1]).unwrap().to_owned());
    let dearrow = "https://dearrow-thumb.ajay.app/api/v1/getThumbnail?videoID=dQw4w9WgXcQ&time=0";
    assert_eq!(with_still("dearrow").as_deref(), Some(dearrow));
    assert_eq!(with_still("video_frame").as_deref(), Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hq2.jpg"));
    assert_eq!(with_still("off"), None);
    let everywhere = nested(&[2], "https://yt3.googleusercontent.com/ytc/avatar123=s88-c-k-c0x00ffffff-no-rj");
    assert_eq!(use_global_image_host(&page), Some(([still, everywhere.clone()].concat(), 1)));

    // The account picture in the navigation bar.
    let mut cfg = Config::default();
    assert_eq!(mutate_guide(&avatar, &cfg, &Rules::default()).0, avatar);
    cfg.privacy.bypass_image_region = true;
    assert_eq!(mutate_guide(&avatar, &cfg, &Rules::default()).0, everywhere);
}
