//! Removes product links and shopping badges from videos without hiding the videos.

use crate::mutator::feed::FeedCtx;
use crate::mutator::ids::*;
use crate::proto::{edit_fields, fields, find_map_at, has_any, has_any_word, walk_bytes, Edit};
use crate::rules::FeedRules;

/// Any of these inside a video's product drawer means it is selling something.
const DRAWER_MARKERS: &[&[u8]] = &[
    b"styled_product_carousel",
    b"gstatic.com/shopping",
    b"yt_outline_experimental_bag",
    b"yt_fill_experimental_bag",
    b"yt_outline_bag",
    b"yt_fill_bag",
    b"Earns commission",
];
/// The icons and label also used by the small badge under a title.
const BADGE_MARKERS: &[&[u8]] = DRAWER_MARKERS.split_at(2).1;
const BAG_ICONS: [u64; 2] = [340493, 340494];

/// Everything that makes an item worth a look for this option.
pub(super) fn markers(rules: &FeedRules) -> Vec<Vec<u8>> {
    let words = rules.merch_shopping_markers.iter().map(String::as_bytes);
    words.chain(DRAWER_MARKERS.iter().copied()).chain([METADATA_ROWS_TAG]).map(Vec::from).collect()
}

pub(super) fn strip_shopping(item: &[u8], ctx: &FeedCtx) -> Option<Vec<u8>> {
    if ctx.groups_in(item) & ctx.policy.filters.shopping == 0 {
        return None;
    }
    let edit = &mut |num, val: &[u8]| match num {
        VIDEO => strip_video(val, &ctx.rules.feed).into(),
        METADATA_ROWS => strip_rows(val).into(),
        1 | 2 | 3 | 5 | 18 | 21 | 8178 | VIDEO_IN_CONTEXT => Edit::Descend,
        _ if ELEMENT_WRAPPERS.contains(&num) => Edit::Descend,
        _ => Edit::Keep,
    };
    walk_bytes(item, 20, &[], edit).map(|(out, _)| out)
}

fn is_product_drawer(drawer: &[u8], rules: &FeedRules) -> bool {
    has_any(drawer, DRAWER_MARKERS) || has_any_word(drawer, &rules.merch_shopping_markers)
}

fn strip_video(video: &[u8], rules: &FeedRules) -> Option<Vec<u8>> {
    let edit = &mut |num, val: &[u8]| match num {
        METADATA_ROWS => strip_rows(val).into(),
        1 | 2 | 3 | 5 | 21 | 8178 => Edit::Descend,
        _ => Edit::Keep,
    };
    edit_fields(video, |num, val| match num {
        33 if is_product_drawer(val, rules) => Edit::Drop,
        18 => walk_bytes(val, 10, &[METADATA_ROWS_TAG], edit).map(|(out, _)| out).into(),
        _ => Edit::Keep,
    })
}

/// Removes shopping badges, and a whole row when nothing else is in it.
fn strip_rows(rows: &[u8]) -> Option<Vec<u8>> {
    edit_fields(rows, |num, row| {
        if num != 1 {
            return Edit::Keep;
        }
        let mut is_empty = true;
        let edited = edit_fields(row, |num, part| {
            if num == 2 && find_map_at(part, &[BADGE], &|badge| is_shopping_badge(badge).then_some(())).is_some() {
                return Edit::Drop;
            }
            is_empty &= num != 2;
            Edit::Keep
        });
        if edited.is_some() && is_empty {
            Edit::Drop
        } else {
            edited.into()
        }
    })
}

fn is_shopping_badge(badge: &[u8]) -> bool {
    let has_bag_icon = |look| {
        fields(look).any(|f| f.number == 2 && f.as_varint().is_some_and(|icon| BAG_ICONS.contains(&icon))).then_some(())
    };
    has_any(badge, BADGE_MARKERS) || find_map_at(badge, &[4], &has_bag_icon).is_some()
}
