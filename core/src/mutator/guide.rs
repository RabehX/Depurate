//! Hides tabs in the bottom navigation bar and above the home page.

use crate::mutator::action_buttons::drop_buttons;
use crate::mutator::ids::{TAB, TABBED_PAGE};
use crate::mutator::rewrite::apply_images;
use crate::mutator::{Ctx, Draft, MutationOutcome};
use crate::proto::{contains_bytes, fields, find_path, has_any, has_any_field_id, map_at, map_field, Field};

pub(super) fn mutate_guide(buf: &[u8], ctx: &Ctx, o: &mut MutationOutcome) -> Option<Vec<u8>> {
    let guide = &ctx.rules.guide;
    let mut draft = Draft::new(buf);
    let edited = map_at(buf, &[guide.items_field, guide.pivot_bar_ext], &mut |bar| {
        let is_shorts =
            |tab: &Field| tab.number == guide.tab_field && tab.as_bytes().is_some_and(|t| is_shorts_tab(t, ctx));
        o.shorts_filtered += fields(bar).filter(is_shorts).count() as u64;
        // The app needs at least one tab.
        drop_buttons(bar, guide.tab_field, true, &|tab| hides_tab(tab, ctx))
    });
    if draft.replace(edited) {
        o.note("guide:filtered_pivot_bar");
    }
    apply_images(&mut draft, ctx, o);
    draft.finish()
}

/// Phones have tabs above the home page, where other devices have a bar with filters.
pub(super) fn hide_home_tabs(page: &[u8], ctx: &Ctx) -> Option<Vec<u8>> {
    let f = &ctx.cfg.feed;
    let is_home = |tab: &[u8]| find_path(tab, &[TAB, 16]) == Some(b"FEwhat_to_watch");
    map_field(page, TABBED_PAGE, |tabs| {
        if !fields(tabs).any(|f| f.number == 1 && f.as_bytes().is_some_and(is_home)) {
            return None;
        }
        drop_buttons(tabs, 1, true, &|tab| {
            let is_hidden = f.hide_filter_bar || (f.hide_subscriptions_tab && contains_bytes(tab, b"FEsubscriptions"));
            is_hidden && !is_home(tab)
        })
    })
}

fn is_shorts_tab(tab: &[u8], ctx: &Ctx) -> bool {
    ctx.cfg.hides_shorts_tab() && contains_bytes(tab, ctx.rules.guide.shorts_marker.as_bytes())
}

fn hides_tab(tab: &[u8], ctx: &Ctx) -> bool {
    let f = &ctx.cfg.feed;
    is_shorts_tab(tab, ctx)
        || (f.hide_create_button
            && (has_any(tab, &[b"FEuploads", b"pivot-creation"]) || has_any_field_id(tab, &[469274066, 324622913])))
        || (f.hide_subscriptions_tab && has_any(tab, &[b"FEsubscriptions", b"pivot-subs"]))
        || (f.hide_you_tab && has_any(tab, &[b"FElibrary", b"FEaccount", b"FEyou", b"pivot-you"]))
        || (f.hide_music_samples_tab && has_any(tab, &[b"FEmusic_immersive", b"FEmusic_samples"]))
        || (f.hide_music_upgrade_tab && has_any(tab, &[b"SPunlimited", b"FEmusic_upgrade"]))
        || (f.hide_music_explore_tab && contains_bytes(tab, b"FEmusic_explore"))
}
