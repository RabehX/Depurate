//! Walks home, search, and watch-page feeds and removes unwanted items.

use std::ops::Deref;

use crate::channel_list::ChannelList;
use crate::mutator::classify::{classify, DropReason, COMMUNITY_PAGE, LIBRARY_PAGE};
use crate::mutator::guide::hide_home_tabs;
use crate::mutator::ids::*;
use crate::mutator::rewrite::{apply_common, open_shorts_in_player, strip_onesie};
use crate::mutator::search::{Groups, PageIndex};
use crate::mutator::shopping::strip_shopping;
use crate::mutator::{Ctx, Draft, MutationOutcome};
use crate::proto::{
    contains_bytes, edit_fields, find_bytes, find_map_at, has_any, has_any_field_id, has_extension, map_at, map_field,
    set_fields, Edit, Field,
};

const MAX_DEPTH: u8 = 18;

/// Messages that hold a list of items, as opposed to being one.
const CONTAINERS: [u32; 8] =
    [TAB, TABBED_PAGE, WATCH_COLUMN, ITEM_SECTION, SHELF_GRID, 172035250, 196607391, 193948706];

#[derive(Default)]
pub(super) struct FeedStats {
    pub ads: u64,
    pub shorts: u64,
    pub ai_channels: u64,
}

impl FeedStats {
    fn drop_item(&mut self, reason: DropReason) -> Edit {
        match reason {
            DropReason::Ad => self.ads += 1,
            DropReason::Short => self.shorts += 1,
            DropReason::AiChannel => self.ai_channels += 1,
            DropReason::Clutter => {}
        }
        Edit::Drop
    }

    pub fn report(&self, o: &mut MutationOutcome) {
        o.ads_blocked += self.ads;
        o.shorts_filtered += self.shorts;
        o.ai_channels_filtered += self.ai_channels;
    }
}

/// What kind of page is being filtered.
#[derive(Clone, Copy)]
pub(super) struct Page<'a> {
    ctx: &'a Ctx<'a>,
    /// Checks this page is spared from; see `classify`.
    pub spares: u8,
    /// Remove every section: the home page while focus mode is on.
    clear_sections: bool,
    /// Remove everything on the watch page except the comments.
    clear_related: bool,
}

impl<'a> Deref for Page<'a> {
    type Target = Ctx<'a>;

    fn deref(&self) -> &Ctx<'a> {
        self.ctx
    }
}

impl<'a> Page<'a> {
    pub fn new(buf: &[u8], ctx: &'a Ctx<'a>) -> Self {
        let mut spares = 0;
        if has_any(buf, &[b"FEcommunity_page", b"FEpost_detail"]) {
            spares |= COMMUNITY_PAGE;
        }
        if has_any(buf, &[b"FEexplore", b"FElibrary", b"FEhistory", b"FEplaylist_aggregation"]) {
            spares |= LIBRARY_PAGE;
        }
        Self { ctx, spares, clear_sections: false, clear_related: false }
    }

    fn browse(buf: &[u8], ctx: &'a Ctx<'a>) -> Self {
        Self { clear_sections: ctx.focus && contains_bytes(buf, b"FEwhat_to_watch"), ..Self::new(buf, ctx) }
    }

    pub fn watch(self) -> Self {
        Self { clear_related: self.cfg.feed.hide_related_videos || self.focus, ..self }
    }

    pub fn ai_channels(&self) -> Option<&'a ChannelList> {
        self.lookups.aislist.filter(|_| self.cfg.integrations.ai_channel_filter)
    }

    pub fn ai_artists(&self) -> Option<&'a ChannelList> {
        self.lookups.ai_artists.filter(|list| self.cfg.integrations.ai_artist_filter && !list.is_empty())
    }
}

/// A page together with the place of every marker in it.
#[derive(Clone, Copy)]
pub(super) struct FeedCtx<'a> {
    page: Page<'a>,
    index: &'a PageIndex<'a>,
}

impl<'a> Deref for FeedCtx<'a> {
    type Target = Page<'a>;

    fn deref(&self) -> &Page<'a> {
        &self.page
    }
}

impl FeedCtx<'_> {
    pub fn groups_in(&self, val: &[u8]) -> Groups {
        self.index.groups_in(val)
    }

    /// Whether some enabled option could act on data with these markers.
    pub fn is_worth_a_look(&self, found: Groups) -> bool {
        found & self.policy.filters.triggers != 0 || self.ai_artists().is_some()
    }

    /// Always false when comments are not hidden.
    fn has_hidden_comments(&self, val: &[u8]) -> bool {
        self.groups_in(val) & self.policy.filters.comment_section != 0
    }

    /// The context for content nested inside a section that was already let through.
    fn nested(self) -> Self {
        Self { page: Page { clear_sections: false, clear_related: false, ..self.page }, ..self }
    }
}

pub(super) fn mutate_browse(buf: &[u8], ctx: &Ctx, o: &mut MutationOutcome) -> Option<Vec<u8>> {
    let mut stats = FeedStats::default();
    let mut draft = Draft::new(buf);
    draft.replace(filter_feed(buf, &Page::browse(buf, ctx), &mut stats));
    draft.replace(expire_music_home(&draft, ctx));
    apply_common(&mut draft, true, ctx, o);
    stats.report(o);
    note_counts("feed", o);
    draft.finish()
}

/// YouTube Music keeps its home page for as long as the server says (1.7 and 34). While it does, it asks for no page
/// when it opens, so there would be nothing to replace with the start page.
fn expire_music_home(page: &[u8], ctx: &Ctx) -> Option<Vec<u8>> {
    let context = find_bytes(page, 1).filter(|context| contains_bytes(context, b"FEmusic_home"))?;
    if ctx.cfg.feed.music_start_page == "home" {
        return None;
    }
    let context = set_fields(context, &[Field::varint(7, 0)])?;
    set_fields(page, &[Field::bytes(1, context), Field::varint(34, 0)])
}

pub(super) fn mutate_streaming_browse(buf: &[u8], ctx: &Ctx, o: &mut MutationOutcome) -> Option<Vec<u8>> {
    let page = Page::browse(buf, ctx);
    let mut stats = FeedStats::default();
    let edited = map_field(buf, 1, |chunk| {
        edit_fields(chunk, |num, val| {
            let mut draft = Draft::new(val);
            match num {
                // The response context must reach the app untouched.
                1 => return Edit::Keep,
                FRAMEWORK_UPDATES => {
                    if ctx.cfg.playback.open_shorts_in_player {
                        o.shorts_rewritten += draft.apply(open_shorts_in_player(&draft));
                    }
                    if ctx.policy.strip_onesie && contains_bytes(&draft, b"initplayback") {
                        o.onesie_stripped += draft.apply(strip_onesie(&draft, ctx));
                    }
                }
                _ => {
                    draft.replace(hide_home_tabs(val, ctx));
                    let filtered = filter_feed(&draft, &page, &mut stats);
                    draft.replace(filtered);
                    apply_common(&mut draft, true, ctx, o);
                }
            }
            draft.finish().into()
        })
    });
    stats.report(o);
    note_counts("browse", o);
    if page.clear_sections && edited.is_some() {
        o.note("browse:focus_mode");
    }
    edited
}

fn note_counts(page: &str, o: &mut MutationOutcome) {
    o.note_count(&format!("{page}:shorts"), o.shorts_filtered);
    o.note_count(&format!("{page}:ads"), o.ads_blocked);
    o.note_count(&format!("{page}:ai_ch"), o.ai_channels_filtered);
    o.note_count(&format!("{page}:onesie"), o.onesie_stripped);
}

/// Filters one page or panel. Returns `None` when nothing in it had to go.
pub(super) fn filter_feed(buf: &[u8], page: &Page, stats: &mut FeedStats) -> Option<Vec<u8>> {
    let index = page.policy.filters.searcher.index(buf);
    filter_message(buf, &FeedCtx { page: *page, index: &index }, MAX_DEPTH, stats)
}

fn filter_message(buf: &[u8], ctx: &FeedCtx, depth_left: u8, stats: &mut FeedStats) -> Option<Vec<u8>> {
    if depth_left == 0 || !(ctx.clear_sections || ctx.clear_related || ctx.is_worth_a_look(ctx.groups_in(buf))) {
        return None;
    }
    let rules = &ctx.rules.feed;
    let deeper = depth_left - 1;
    edit_fields(buf, |num, val| {
        if is_ad(num, val, ctx) {
            return stats.drop_item(DropReason::Ad);
        }
        if num == rules.section_list_ext {
            return filter_section_list(val, ctx, deeper, stats).into();
        }
        if num == ITEM_SECTION || num == SHELF_GRID {
            return filter_items(val, ctx, deeper, stats).0.into();
        }
        if let Some(edit) = filter_wrapped_items(val, ctx, deeper, stats) {
            return edit;
        }
        let is_container = has_extension(val, rules.section_list_ext) || has_any_field_id(val, &CONTAINERS);
        if !is_container && val.len() < rules.max_item_bytes {
            if has_any_field_id(val, &[rules.element_renderer_ext, VIDEO_IN_CONTEXT]) {
                return filter_item(val, ctx, stats);
            }
            if has_any_field_id(val, &[rules.rich_section_ext, 221496734]) {
                if let Some(reason) = classify(val, ctx) {
                    return stats.drop_item(reason);
                }
            }
        }
        if num == FRAMEWORK_UPDATES || ELEMENT_WRAPPERS.contains(&num) {
            return Edit::Keep;
        }
        filter_message(val, ctx, deeper, stats).into()
    })
}

fn is_ad(num: u32, val: &[u8], ctx: &FeedCtx) -> bool {
    let ads = &ctx.rules.feed.ad_extensions;
    ctx.cfg.feed.hide_feed_ads && (ads.contains(&num) || has_any_field_id(val, ads))
}

fn filter_section_list(buf: &[u8], ctx: &FeedCtx, depth_left: u8, stats: &mut FeedStats) -> Option<Vec<u8>> {
    let deeper = depth_left.saturating_sub(1);
    edit_fields(buf, |num, val| match num {
        1 => filter_section(val, ctx, deeper, stats),
        // Continuations load more of the same sections.
        2 if ctx.clear_related || ctx.clear_sections => Edit::Drop,
        2 => Edit::Keep,
        6 if ctx.cfg.feed.hide_filter_bar && is_filter_bar(val) => Edit::Drop,
        _ => filter_message(val, ctx, deeper, stats).into(),
    })
}

fn is_filter_bar(header: &[u8]) -> bool {
    has_extension(header, FILTER_CHIPS) || contains_bytes(header, b"chip_bar")
}

fn filter_section(section: &[u8], ctx: &FeedCtx, depth_left: u8, stats: &mut FeedStats) -> Edit {
    if ctx.clear_sections {
        return Edit::Drop;
    }
    if is_ad(1, section, ctx) {
        return stats.drop_item(DropReason::Ad);
    }
    let rules = &ctx.rules.feed;
    if has_extension(section, ITEM_SECTION) {
        let is_comments = section_id(section).is_some_and(|id| id.starts_with("comment"));
        let is_hidden = ctx.cfg.feed.hide_comments && (is_comments || ctx.has_hidden_comments(section));
        if is_hidden || (ctx.clear_related && !is_comments) {
            return Edit::Drop;
        }
    }
    if has_extension(section, rules.rich_section_ext) {
        if ctx.clear_related {
            return Edit::Drop;
        }
        return filter_wrapped_items(section, ctx, depth_left, stats)
            .unwrap_or_else(|| classify(section, ctx).map_or(Edit::Keep, |reason| stats.drop_item(reason)));
    }
    if let Some(edit) = filter_wrapped_items(section, ctx, depth_left, stats) {
        return edit;
    }
    if has_any_field_id(section, &[rules.element_renderer_ext, VIDEO_IN_CONTEXT]) {
        return filter_item(section, ctx, stats);
    }
    filter_message(section, ctx, depth_left, stats).into()
}

fn section_id(section: &[u8]) -> Option<&str> {
    find_map_at(section, &[ITEM_SECTION, 7], &|id| std::str::from_utf8(id).ok())
}

/// Filters a message whose items sit inside an item section or a shelf. A wrapper left without
/// items is removed. Returns `None` for any other kind of message.
fn filter_wrapped_items(wrapper: &[u8], ctx: &FeedCtx, depth_left: u8, stats: &mut FeedStats) -> Option<Edit> {
    let shelf_path = [ctx.rules.feed.rich_section_ext, 5, SHELF_GRID];
    let is_shelf = || find_map_at(wrapper, &shelf_path, &|_| Some(())).is_some();
    let path: &[u32] = if has_extension(wrapper, ITEM_SECTION) {
        &[ITEM_SECTION]
    } else if is_shelf() {
        &shelf_path
    } else {
        return None;
    };
    let mut emptied = false;
    let edited = map_at(wrapper, path, &mut |items| {
        let (edited, is_empty) = filter_items(items, ctx, depth_left.saturating_sub(1), stats);
        emptied |= is_empty;
        edited
    });
    Some(if emptied { Edit::Drop } else { edited.into() })
}

/// Filters the items of one section. Also tells whether that removed all of them.
fn filter_items(section: &[u8], ctx: &FeedCtx, depth_left: u8, stats: &mut FeedStats) -> (Option<Vec<u8>>, bool) {
    let rules = &ctx.rules.feed;
    let mut kept = 0;
    let edited = edit_fields(section, |num, item| {
        if num != 1 {
            return Edit::Keep;
        }
        let mut edit = filter_item(item, ctx, stats);
        let item = if let Edit::Replace(cleaned) = &edit { cleaned } else { item };
        if ctx.has_hidden_comments(item) {
            return Edit::Drop;
        }
        if !matches!(edit, Edit::Drop) && has_extension(item, rules.section_list_ext) {
            if let Some(nested) = filter_message(item, &ctx.nested(), depth_left, stats) {
                edit = Edit::Replace(nested);
            }
        }
        kept += u32::from(!matches!(edit, Edit::Drop));
        edit
    });
    let is_empty = edited.is_some() && kept == 0;
    (edited, is_empty)
}

/// Hides one item, or removes only its shopping parts.
fn filter_item(item: &[u8], ctx: &FeedCtx, stats: &mut FeedStats) -> Edit {
    let cleaned = strip_shopping(item, ctx);
    match classify(cleaned.as_deref().unwrap_or(item), ctx) {
        Some(reason) => stats.drop_item(reason),
        None => cleaned.into(),
    }
}
