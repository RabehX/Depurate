//! Edits the Shorts player and links that lead into it.

use crate::mutator::ids::*;
use crate::mutator::rewrite::{open_shorts_in_player, strip_onesie};
use crate::mutator::{player, Ctx, Draft, MutationOutcome};
use crate::proto::{
    drop_fields, edit_fields, fields, has_any, has_any_field_id, has_any_word, map_at, map_field, Edit,
};
use crate::rules::Rules;

/// Where the buttons and links on top of a Short are, and the columns they form.
const OVERLAY: [u32; 10] = [139970731, 61, ELEMENT, 172660663, 1, 168777401, 5, LOCKUP, 1, 2041];
const LINK_ROWS: u32 = 1198;
const BUTTON_ROWS: u32 = 1092;
/// Where a list of Shorts holds the details of one that was loaded in advance.
const PRELOADED: [u32; 4] = [1, REEL_WATCH_ENDPOINT, 44, 2];

pub(super) fn mutate_resolve_url(buf: &[u8], ctx: &Ctx, o: &mut MutationOutcome) -> Option<Vec<u8>> {
    let mut draft = Draft::new(buf);
    if ctx.cfg.playback.open_shorts_in_player {
        o.shorts_rewritten = draft.apply(open_shorts_in_player(&draft));
        o.note_count("resolve_url:shorts_rewritten", o.shorts_rewritten);
    }
    if ctx.policy.strip_onesie {
        o.onesie_stripped = draft.apply(strip_onesie(&draft, ctx));
        o.note_count("resolve_url:onesie", o.onesie_stripped);
    }
    draft.finish()
}

pub(super) fn mutate_watch_sequence(buf: &[u8], ctx: &Ctx, o: &mut MutationOutcome) -> Option<Vec<u8>> {
    let edited = edit_fields(buf, |num, entry| {
        if !matches!(num, 2 | 4) {
            return Edit::Keep;
        }
        if ctx.blocks_any_ads() && is_ad_or_promo(entry, ctx.rules) {
            o.ads_blocked += 1;
            return Edit::Drop;
        }
        let mut draft = Draft::new(entry);
        if ctx.policy.strip_onesie {
            o.onesie_stripped += draft.apply(strip_onesie(entry, ctx));
        }
        draft.replace(map_at(&draft, &PRELOADED, &mut |short| clean_short(short, ctx)));
        draft.finish().into()
    });
    o.note_count("reel:ads_blocked", o.ads_blocked);
    edited
}

fn is_ad_or_promo(entry: &[u8], rules: &Rules) -> bool {
    let promo_wrappers = [1, 22, REEL_WATCH_ENDPOINT, 174116574];
    has_any_field_id(entry, &rules.feed.ad_extensions)
        || has_any(
            entry,
            &[AD_SLOT_TAG, b"reel_watch_follow_up_survey", b"in_short_survey", b"googleadservices.com", b"ad_slot"],
        )
        || fields(entry)
            .filter(|f| f.number == 1)
            .any(|f| f.as_borrowed_bytes().is_some_and(|c| has_nested(c, REEL_PROMO_COMMAND, &promo_wrappers, 8)))
}

/// Whether `ext` appears in `buf`, looking only inside the given wrapper fields.
pub(super) fn has_nested(buf: &[u8], ext: u32, wrappers: &[u32], depth_left: u8) -> bool {
    fields(buf).any(|f| {
        f.number == ext
            || depth_left > 0
                && wrappers.contains(&f.number)
                && f.as_borrowed_bytes().is_some_and(|val| has_nested(val, ext, wrappers, depth_left - 1))
    })
}

/// Removes the links, buttons and comment bar that clutter a Short.
pub(super) fn clean_short(short: &[u8], ctx: &Ctx) -> Option<Vec<u8>> {
    if !ctx.cfg.feed.hide_shorts_clutter {
        return None;
    }
    let is_clutter = |val: &[u8]| has_any_word(val, &ctx.rules.feed.shorts_clutter_markers);
    edit_fields(short, |num, val| match num {
        3 => map_at(val, &OVERLAY, &mut |columns| {
            edit_fields(columns, |num, column| {
                let rows = match num {
                    1 => LINK_ROWS,
                    3 => BUTTON_ROWS,
                    _ => return Edit::Keep,
                };
                map_field(column, rows, |rows| drop_fields(rows, |num, row| num == 1 && is_clutter(row))).into()
            })
        })
        .into(),
        30 if is_clutter(val) => Edit::Drop,
        _ => Edit::Keep,
    })
}

pub(super) fn mutate_item_watch(buf: &[u8], ctx: &Ctx, o: &mut MutationOutcome) -> Option<Vec<u8>> {
    let mut draft = Draft::new(buf);
    draft.replace(clean_short(buf, ctx));
    draft.replace(edit_fields(&draft, |num, val| {
        if num == 4 {
            return player::mutate_player(val, ctx, o).into();
        }
        let mut part = Draft::new(val);
        if ctx.policy.strip_onesie {
            o.onesie_stripped += part.apply(strip_onesie(val, ctx));
        }
        part.finish().into()
    }));
    draft.finish()
}
