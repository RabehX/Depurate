//! Every byte that arrives can be wrong, by accident or on purpose. Nothing here may crash.

use super::support::*;
use crate::proto::{encode_varint_into, has_any_field_id};

/// Hands the same bytes to everything that reads bytes from outside.
fn read_everywhere(buf: &[u8], policy: &Policy) {
    let _ = parse_sni_from_client_hello(buf);
    for encoding in ["gzip", "deflate"] {
        let _ = decompress_body(encoding, &Bytes::copy_from_slice(buf));
    }
    let enr = ExternalEnrichment {
        ryd_dislikes: Some(42_000),
        dearrow_title: Some("New title".into()),
        ..Default::default()
    };
    let was_valid = decode_fields(buf).is_ok();
    for endpoint in ENDPOINTS {
        let path = format!("/youtubei/v1/{endpoint}");
        let (edited, _) = mutate_response(&path, buf, policy, &enr, Lookups::default());
        let is_valid = edited.is_none_or(|edited| decode_fields(&edited).is_ok());
        assert!(is_valid || !was_valid, "{endpoint} broke {buf:?}");
        let _ = mutate_outgoing_request(&path, buf, &policy.cfg, true);
    }
}

/// Texts and numbers that make the edits look closer.
const BAIT: [&[u8]; 14] = [
    b"video_display_button_group_layout.eml",
    b"shorts_lockup_view_model.eml",
    b"googleadservices.com/pagead/aclk",
    b"https://www.youtube.com/redirect?q=https%3A%2F%2Fexample.org%",
    b"https://i.ytimg.com/vi/",
    b"?si=deadbeef1234",
    b"initplayback",
    b"Earns commission yt_outline_experimental_bag",
    b"\x16\x03\x01\x00\x05\x01\x00\x00\x01\x00",
    b"\x0a\xff\xff\x7f",
    b"\x0a\xff\xff\xff\xff\xff\xff\xff\xff\xff\x01",
    b"\xff\xfe\xfd\x80",
    AD_SLOT_TAG,
    METADATA_ROWS_TAG,
];

#[test]
fn random_bytes_are_harmless() {
    let policy = policy(&everything_on(), &Rules::default());
    let mut random = Random(0x5A55_4C41_4C5F_4655);
    BAIT.iter().for_each(|bait| read_everywhere(bait, &policy));
    for round in 0..400 {
        let len = random.below(512);
        let mut buf = random.bytes(len);
        let at = random.below(len + 1);
        buf.splice(at..at, BAIT[round % BAIT.len()].iter().copied());
        if round % 3 == 0 {
            buf = [1, 4, 7, 8, 14, 19].iter().flat_map(|&number| nested(&[number], buf.as_slice())).collect();
        }
        read_everywhere(&buf, &policy);
        let text = String::from_utf8_lossy(&buf);
        assert!(Rules::from_json(&text).is_err());
        assert!(Config::from_import(&text, &policy.cfg).is_err());
    }
}

/// A connection can break at any byte, and any bit can be wrong.
#[test]
fn damaged_pages_are_harmless() {
    let policy = policy(&everything_on(), &Rules::default());
    let watched = nested(&[172660663, 1, 168777401, 5, VIDEO, 18, 1, 1, 2], "12:30");
    let label = nested(&[METADATA_ROWS, 1, 2, BADGE, 7], "yt_outline_experimental_bag");
    let page = feed(&[card("carousel_ad.eml|x"), card(watched), card(label)]);
    let video = nested(&[7, WATCH_COLUMN, 3, AUTOPLAY, 1, 2], "next");
    let player = nested(&[1, 2, 4, 3, 5], "video/mp4; codecs=\"avc1\"");
    let whole = [nested(&[1, 9], page.as_slice()), page, video, player].concat();
    for end in 0..whole.len() {
        read_everywhere(&whole[..end], &policy);
        let mut flipped = whole.clone();
        flipped[end] ^= 1 << (end % 8);
        read_everywhere(&flipped, &policy);
    }
}

#[test]
fn deep_messages_do_not_exhaust_the_stack() {
    let policy = policy(&everything_on(), &Rules::default());
    for wrappers in [&[1, 7, 8, SECTION_LIST, ITEM_SECTION][..], &[1, ELEMENT], &[DECORATED_AVATAR], &[COMMAND, 1]] {
        let path: Vec<u32> = wrappers.iter().copied().cycle().take(5_000).collect();
        read_everywhere(&nested(&path, "video_display_full_layout.eml?si=abc initplayback"), &policy);
    }
}

/// On 32-bit phones, a length or number above 4 GiB must not turn into a small one.
#[test]
fn oversized_numbers_are_refused() {
    let number = |value: u64| {
        let mut out = Vec::new();
        encode_varint_into(value, &mut out);
        out
    };
    let ad_slot = u64::from(AD_SLOT_848);
    let flag = |field: u64| [number(field << 3), number(1)].concat();
    let long = [number(1 << 3 | 2), number(0x1_0000_0004), b"abcd".to_vec(), flag(ad_slot)].concat();
    for buf in [long, flag(0), flag(0x2000_0000), flag(0x1_0000_0000 + ad_slot)] {
        assert!(decode_fields(&buf).is_err(), "{buf:?}");
        assert!(!has_any_field_id(&buf, &[AD_SLOT_848]), "{buf:?}");
    }
    assert!(has_any_field_id(&flag(ad_slot), &[AD_SLOT_848]));
}
