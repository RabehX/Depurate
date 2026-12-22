//! The page of a video, which arrives in parts and leaves in parts.

use super::support::*;
use crate::compression::{pack_parts, Unpacker};
use crate::http_client::SharedHttpClient;
use crate::integrations::RydVotes;
use crate::proto::first_field_size;
use http_body_util::{BodyExt, Channel};
use tokio::time::timeout;

const GET_WATCH: &str = "/youtubei/v1/get_watch";
const VIDEO: &str = "aqz-KE-bpKQ";

/// The first part: the player, with an ad in field 7.
fn player_part() -> Vec<u8> {
    let details = [nested(&[1], VIDEO), nested(&[15], "Uploader's title")].concat();
    nested(&[1, 2], [nested(&[7], "an ad"), nested(&[11], details)].concat())
}

/// The second part: the page around the player, with an ad in field 53.
fn page_part() -> Vec<u8> {
    nested(&[1, 3], [nested(&[53], "an ad"), nested(&[8], "Uploader's title")].concat())
}

/// Settings that ask no other service.
fn offline() -> Config {
    let mut cfg = Config::default();
    cfg.integrations.ryd = false;
    cfg.integrations.sponsorblock = false;
    cfg
}

#[test]
fn video_starts_while_its_page_is_still_on_the_way() {
    let (mut server, body) = Channel::new(4);
    let ((first, rest), state) = while_arriving(offline(), GET_WATCH, &[], body.boxed(), |answer| async move {
        let mut answer = answer.into_body();
        server.send_data(player_part().into()).await.unwrap();
        // The server sends the page only after the app has the player.
        let first = timeout(Duration::from_secs(2), answer.frame()).await.expect("the player is held back");
        server.send_data(page_part().into()).await.unwrap();
        drop(server);
        (first.unwrap().unwrap().into_data().unwrap(), answer.collect().await.unwrap().to_bytes())
    });
    assert!(has(&first, VIDEO) && !has(&first, "an ad"));
    assert!(has(&rest, "Uploader's title") && !has(&rest, "an ad"));
    assert_eq!(state.stats.ads_blocked.load(Relaxed), 2);
    assert_eq!(state.stats.requests_mutated.load(Relaxed), 1, "one answer, however many parts it has");
}

/// Passes a whole answer through, in pieces of the given sizes, and returns what the app gets.
fn pass_on(pieces: Vec<Vec<u8>>, head: &'static [(&'static str, &'static str)]) -> Result<Vec<u8>, String> {
    let (mut server, body) = Channel::new(4);
    let read = |answer: Response<hyper::body::Incoming>| async move {
        assert!(["content-length", "content-encoding"].iter().all(|name| !answer.headers().contains_key(*name)));
        assert_eq!(answer.headers()["cache-control"], "no-store, no-cache, must-revalidate");
        let send = tokio::spawn(async move {
            for piece in pieces {
                server.send_data(piece.into()).await.unwrap();
            }
        });
        let body = answer.into_body().collect().await;
        send.await.unwrap();
        body.map(|body| body.to_bytes().to_vec()).map_err(|e| e.to_string())
    };
    while_arriving(offline(), GET_WATCH, head, body.boxed(), read).0
}

#[test]
fn page_is_the_same_wherever_it_is_cut() {
    let page = [player_part(), nested(&[15], ""), page_part(), nested(&[15], "")].concat();
    let expected = mutate_get_watch(&page, &offline(), &Rules::default(), &ExternalEnrichment::default()).0;
    assert!(expected.len() < page.len());
    for size in [1, 7, 64, page.len()] {
        assert_eq!(pass_on(page.chunks(size).map(<[u8]>::to_vec).collect(), &[]).unwrap(), expected, "{size} bytes");
    }
    let packed = pack_parts(&[&player_part(), &nested(&[15], ""), &page_part(), &nested(&[15], "")]).concat();
    for size in [1, 64, packed.len()] {
        let pieces = packed.chunks(size).map(<[u8]>::to_vec).collect();
        assert_eq!(pass_on(pieces, &[("content-encoding", "gzip")]).unwrap(), expected, "{size} packed bytes");
    }
}

#[test]
fn what_cannot_be_read_is_passed_on_unchanged() {
    let edited = mutate_get_watch(&player_part(), &offline(), &Rules::default(), &ExternalEnrichment::default()).0;
    let junk = b"\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff not a message".to_vec();
    assert_eq!(pass_on(vec![junk.clone()], &[]).unwrap(), junk);
    let then_junk = pass_on(vec![player_part(), junk.clone(), page_part()], &[]).unwrap();
    assert_eq!(then_junk, [edited.clone(), junk, page_part()].concat(), "from there on nothing is edited");

    let cut = page_part()[..9].to_vec();
    assert_eq!(pass_on(vec![player_part(), cut.clone()], &[]).unwrap(), [edited, cut].concat());
    let packed = pack_parts(&[&player_part(), &page_part()]);
    let gzip: &[_] = &[("content-encoding", "gzip")];
    pass_on(vec![packed[0].clone()], gzip).expect_err("the app has to know that the rest is missing");
    pass_on(vec![packed[0].clone(), b"not gzip".to_vec()], gzip).expect_err("damaged on the way");
}

#[test]
fn size_of_a_field_is_known_once_it_is_complete() {
    let part = player_part();
    for end in 0..part.len() {
        assert_eq!(first_field_size(&part[..end]), Ok(None), "cut after {end} bytes");
    }
    assert_eq!(first_field_size(&[part.clone(), page_part()].concat()), Ok(Some(part.len())));
    assert!(first_field_size(&[0x0f]).is_err() && first_field_size(&[0]).is_err());
}

#[test]
fn unpacking_does_not_wait_for_the_end() {
    let parts: [&[u8]; 3] = [b"first", &[7; 100_000], b"last"];
    let packed = pack_parts(&parts);
    let mut unpacker = Unpacker::new("gzip").unwrap();
    for (part, packed) in parts.iter().zip(&packed) {
        let mut out = Vec::new();
        unpacker.feed(packed, &mut out).unwrap();
        assert!(out == *part && !unpacker.is_complete());
    }
    let mut out = Vec::new();
    unpacker.feed(&[&packed[3][..], b"behind the end"].concat(), &mut out).unwrap();
    unpacker.feed(b"more of it", &mut out).unwrap();
    assert!(out.is_empty() && unpacker.is_complete());

    assert!(["br", "zstd", "dcb", "deflate"].iter().all(|encoding| Unpacker::new(encoding).is_none()));
    let bomb = compress_body("gzip", vec![0; 40 << 20]).unwrap();
    assert!(Unpacker::new("gzip").unwrap().feed(&bomb, &mut Vec::new()).unwrap_err().contains("limit"));
}

/// The part of the page with the like button, which gets the dislike count.
fn like_part() -> Vec<u8> {
    let like = &Rules::default().ryd;
    nested(&[1, 3, like.framework_updates_field, 1, 1, 3, like.video_like_entity_ext, 4, 1], "111K")
}

fn watch_page(cfg: Config) -> WatchPage {
    crate::http_client::install_crypto_provider();
    let state = daemon_state(cfg.clone(), SharedHttpClient::new());
    WatchPage::new(Facts { policy: Arc::new(policy(&cfg, &Rules::default())), state })
}

#[test]
fn video_does_not_wait_for_its_dislikes() {
    run_async(async {
        let mut cfg = offline();
        cfg.integrations.ryd = true;
        let quick = Duration::from_millis(500);

        let mut page = watch_page(cfg.clone());
        page.votes.ask(std::future::pending());
        let player = timeout(quick, page.edit(player_part().into())).await.expect("the player waits");
        assert!(!has(&player.unwrap(), "an ad"));
        let likes = timeout(Duration::from_secs(3), page.edit(like_part().into())).await.expect("no time limit");
        assert_eq!(likes, None, "shown without a count");
        assert_eq!(timeout(quick, page.edit(like_part().into())).await.expect("waits a second time"), None);

        let mut page = watch_page(cfg);
        page.votes.ask(async { Some(RydVotes { likes: Some(111_000), dislikes: Some(48) }) });
        page.edit(player_part().into()).await;
        for _ in 0..2 {
            assert!(has(&page.edit(like_part().into()).await.unwrap(), "111K · 48"), "in every part");
        }
    });
}

#[test]
fn dislikes_follow_the_likes_in_every_layout() {
    let ids = &Rules::default().ryd;
    let entity = [1, 3, ids.framework_updates_field, 1, 1, 3, ids.video_like_entity_ext];
    let enr = ExternalEnrichment { ryd_dislikes: Some(167_000), ..Default::default() };
    let shown = |place: &[u32], likes: &str| {
        let field = [&entity, place].concat();
        let (edited, _) = mutate_get_watch(&nested(&field, likes), &Config::default(), &Rules::default(), &enr);
        String::from_utf8(field_at(&edited, &field).unwrap().as_borrowed_bytes().unwrap().to_vec()).unwrap()
    };
    let on_the_button = |likes: &str| shown(&[4, 1], likes);
    assert_eq!(on_the_button("20M"), "20M · 167K");
    assert_eq!(on_the_button("20 مليون"), "\u{2066}20 \u{200e}مليون\u{200e} · 167K\u{2069}");

    // Some layouts have no text on the button and show the likes next to the views.
    let next_to_the_views = |likes: &str| shown(&[25, 1, 1], likes);
    assert_eq!(next_to_the_views("20M likes"), "20M likes · 167K");
    assert_eq!(next_to_the_views("20 مليون معجب"), "20 مليون معجب · 167K");
}

#[test]
fn page_knows_what_came_before() {
    run_async(async {
        let mut cfg = offline();
        cfg.integrations.dearrow = true;
        let mut page = watch_page(cfg);
        let state = Arc::clone(&page.look_up.state);
        state.integrations.remember_title(VIDEO, "A better title");
        assert!(has(&page.edit(player_part().into()).await.unwrap(), "A better title"));

        let column = [nested(&[2, PLAYLIST_PANEL, 5], "RDmix"), nested(&[3], "Uploader's title")].concat();
        for _ in 0..2 {
            let edited = page.edit(nested(&[1, 3, 7, WATCH_COLUMN], column.clone()).into()).await.unwrap();
            assert!(has(&edited, "A better title") && !has(&edited, "Uploader's title"));
        }
    });
}

#[test]
fn translated_title_is_replaced_in_the_whole_page() {
    run_async(async {
        let mut cfg = offline();
        cfg.integrations.dearrow = true;
        let mut page = watch_page(cfg);
        let state = Arc::clone(&page.look_up.state);
        state.integrations.remember_title(VIDEO, "A better title");
        page.edit(player_part().into()).await.unwrap();

        // The player has the title as it was written, the page around it a translated one.
        let headline = nested(&HEADLINE, "Titre traduit");
        let description = nested(&[25, ENGAGEMENT_PANEL, 3, 1], "Titre traduit");
        for part in [headline, description] {
            let edited = page.edit(nested(&[1, 3], part).into()).await.unwrap();
            assert!(has(&edited, "A better title") && !has(&edited, "Titre traduit"));
        }
    });
}
