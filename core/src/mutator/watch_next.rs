//! Edits the page around a playing video: related videos, comments, overlays, autoplay.

use crate::mutator::action_buttons::hide_action_buttons;
use crate::mutator::feed::{filter_feed, FeedStats, Page};
use crate::mutator::ids::*;
use crate::mutator::links::clean_message_links;
use crate::mutator::meta::is_mix;
use crate::mutator::rewrite::{apply_common, replace_text, show_channel_names, strip_onesie};
use crate::mutator::{Ctx, Draft, MutationOutcome};
use crate::proto::{
    contains_bytes, decode_fields, drop_fields, edit_fields, encode_fields, fields, find_bytes, find_path, has_any,
    has_any_field_id, has_any_word, has_extension, map_at, map_field, set_fields, Edit, Field,
};

const MAIN_COLUMN: u32 = 7;
/// Where the framework updates hold a comment.
const COMMENT: [u32; 4] = [1, 1, 3, 40];
const DESCRIPTION_PANEL: &[u8] = b"video-description-ep-identifier";

/// `title` is the one the page shows, when it is known.
pub(super) fn mutate_watch_next(
    buf: &[u8],
    title: Option<&str>,
    ctx: &Ctx,
    o: &mut MutationOutcome,
) -> Option<Vec<u8>> {
    let page = WatchPage { ctx, feed: Page::new(buf, ctx) };
    // The main column goes first: when it stops autoplay, the player overlays have to follow.
    let mut stops_autoplay = ctx.cfg.feed.hide_autoplay_preview;
    let main = find_bytes(buf, MAIN_COLUMN);
    let mut main = main.and_then(|column| page.edit_main_column(column, &mut stops_autoplay, o));
    let edited = edit_fields(buf, |num, val| match num {
        1 => Edit::Keep,
        MAIN_COLUMN => main.take().into(),
        14 => page.edit_player_overlays(val, stops_autoplay, o).into(),
        25 => page.edit_panel(val, o),
        53 if ctx.blocks_any_ads() => {
            o.ads_blocked += 1;
            o.note("wn:strip_ad_slot_f53");
            Edit::Drop
        }
        19 | 29 if ctx.cfg.playback.disable_popup_panels && has_any_field_id(val, &POPUP_ACTIONS) => {
            o.note("wn:strip_popup_action");
            Edit::Drop
        }
        8 | 10 | 19 | 20 => page.edit_list(val, num == 19, o).into(),
        _ => page.edit_other(num, val, o),
    });
    let mut draft = Draft::new(buf);
    draft.replace(edited);
    if let (Some(shown), Some((better, _))) = (title, ctx.new_title()) {
        draft.replace(replace_text(&draft, shown, better));
    }
    if ctx.policy.strip_onesie && contains_bytes(&draft, b"initplayback") {
        o.onesie_stripped += draft.apply(strip_onesie(&draft, ctx));
    }
    draft.finish()
}

struct WatchPage<'a> {
    ctx: &'a Ctx<'a>,
    feed: Page<'a>,
}

impl WatchPage<'_> {
    fn filter(&self, draft: &mut Draft, o: &mut MutationOutcome) {
        let mut stats = FeedStats::default();
        draft.replace(filter_feed(draft, &self.feed.watch(), &mut stats));
        stats.report(o);
    }

    fn edit_main_column(&self, column: &[u8], stops_autoplay: &mut bool, o: &mut MutationOutcome) -> Option<Vec<u8>> {
        let mut draft = Draft::new(column);
        self.filter(&mut draft, o);
        if draft.replace(edit_autoplay(&draft, self.ctx, stops_autoplay)) {
            o.note("wn:autoplay_ctrl");
        }
        if draft.replace(hide_action_buttons(&draft, self.ctx.cfg)) {
            o.note("wn:action_buttons");
        }
        apply_common(&mut draft, false, self.ctx, o);
        show_channel_names(&mut draft, self.ctx, o);
        draft.finish()
    }

    fn edit_list(&self, list: &[u8], has_comments: bool, o: &mut MutationOutcome) -> Option<Vec<u8>> {
        let mut draft = Draft::new(list);
        self.filter(&mut draft, o);
        apply_common(&mut draft, false, self.ctx, o);
        if has_comments {
            show_channel_names(&mut draft, self.ctx, o);
        }
        draft.finish()
    }

    /// Panels slide up over the page: comments, chapters, live chat, products.
    fn edit_panel(&self, panel: &[u8], o: &mut MutationOutcome) -> Edit {
        let (cfg, rules) = (self.ctx.cfg, &self.ctx.rules.feed);
        if find_path(panel, &[ENGAGEMENT_PANEL, 1]) == Some(DESCRIPTION_PANEL) {
            let mut draft = Draft::new(panel);
            draft.replace(self.clean_description(panel));
            draft.replace(clean_message_links(&draft, self.ctx));
            return draft.finish().into();
        }
        if cfg.feed.hide_feed_ads && has_any_word(panel, &rules.popup_ad_panel_ids) {
            o.ads_blocked += 1;
            o.note("wn:strip_ad_panel");
            return Edit::Drop;
        }
        let is_live_chat =
            || has_any(panel, &[b"PAchat", b"live-chat-item-section"]) || has_any_word(panel, &rules.live_chat_markers);
        let removed = if cfg.feed.hide_comments && has_any_word(panel, &rules.comment_section_markers) {
            Some("comments")
        } else if cfg.feed.hide_action_ask && contains_bytes(panel, b"PAyouchat") {
            Some("ask")
        } else if cfg.feed.hide_live_chat && is_live_chat() {
            Some("live_chat")
        } else if cfg.feed.hide_merch_shopping && has_any_word(panel, &rules.merch_shopping_markers) {
            Some("merch")
        } else {
            None
        };
        if let Some(kind) = removed {
            o.note(format!("wn:strip_{kind}_panel"));
            return Edit::Drop;
        }
        let mut draft = Draft::new(panel);
        if cfg.playback.disable_popup_panels && draft.replace(collapse_panel(panel)) {
            o.note("wn:collapse_popup_panel");
        }
        show_channel_names(&mut draft, self.ctx, o);
        draft.replace(clean_message_links(&draft, self.ctx));
        draft.finish().into()
    }

    /// The description also holds other sections, and a field for asking about the video.
    fn clean_description(&self, panel: &[u8]) -> Option<Vec<u8>> {
        let (feed, rules) = (&self.ctx.cfg.feed, &self.ctx.rules.feed);
        let unwanted = [
            (feed.hide_description_clutter, &rules.description_clutter_markers),
            (feed.hide_info_cards, &rules.infocard_litho_markers),
            (feed.hide_merch_shopping, &rules.merch_shopping_markers),
        ];
        let is_unwanted =
            |num, item: &[u8]| num == 1 && unwanted.iter().any(|(on, words)| *on && has_any_word(item, words));
        let hides_ask = feed.hide_action_ask || feed.hide_description_clutter;
        map_field(panel, ENGAGEMENT_PANEL, |state| {
            edit_fields(state, |num, val| match num {
                3 => map_at(val, &[rules.section_list_ext, 1, ITEM_SECTION], &mut |items| {
                    drop_fields(items, is_unwanted)
                })
                .into(),
                10 if hides_ask && contains_bytes(val, b"PAyouchat") => Edit::Drop,
                _ => Edit::Keep,
            })
        })
    }

    fn edit_player_overlays(&self, overlays: &[u8], stops_autoplay: bool, o: &mut MutationOutcome) -> Option<Vec<u8>> {
        let feed = &self.ctx.cfg.feed;
        let mut draft = Draft::new(overlays);
        if self.ctx.blocks_any_ads() && draft.replace(drop_fields(&draft, |num, _| num == AD_OVERLAY)) {
            o.ads_blocked += 1;
            o.note("wn14:strip_ad_overlay");
        }
        let holds = |val: &[u8], text: &[u8], ext| contains_bytes(val, text) || has_extension(val, ext);
        if feed.hide_endscreen_cards && contains_bytes(&draft, b"end_screen") {
            let is_endscreen = |num, val: &[u8]| num == 3 && holds(val, b"end_screen", ENDSCREEN_OVERLAY);
            if draft.replace(map_field(&draft, PLAYER_OVERLAYS, |overlay| drop_fields(overlay, is_endscreen))) {
                o.note("wn:strip_endscreen");
            }
        } else if feed.hide_autoplay_preview {
            let is_preview = |num, val: &[u8]| num == 3 && holds(val, b"autoplay", AUTOPLAY_OVERLAY);
            if draft.replace(map_field(&draft, PLAYER_OVERLAYS, |overlay| drop_fields(overlay, is_preview))) {
                o.note("wn:strip_autoplay_endscreen");
            }
        }
        let is_countdown = |num, val: &[u8]| stops_autoplay && num == 4 && has_extension(val, AUTOPLAY_OVERLAY);
        if draft.replace(map_field(&draft, PLAYER_OVERLAYS, |overlay| drop_fields(overlay, is_countdown))) {
            o.note("wn:strip_overlay_autoplay");
        }
        if draft.replace(hide_action_buttons(&draft, self.ctx.cfg)) {
            o.note("wn:fullscreen_buttons");
        }
        if feed.hide_feed_ads {
            let mut stats = FeedStats::default();
            let filtered = filter_feed(&draft, &self.feed, &mut stats);
            if stats.ads > 0 {
                draft.replace(filtered);
                o.ads_blocked += stats.ads;
                o.note_count("wn14:ads", stats.ads);
            }
        }
        draft.finish()
    }

    fn edit_other(&self, num: u32, val: &[u8], o: &mut MutationOutcome) -> Edit {
        let (ctx, rules) = (self.ctx, self.ctx.rules);
        if num != FRAMEWORK_UPDATES && ctx.blocks_any_ads() && has_any_field_id(val, &rules.feed.ad_extensions) {
            o.ads_blocked += 1;
            o.note(format!("wn:strip_ad_ext_f{num}"));
            return Edit::Drop;
        }
        let mut draft = Draft::new(val);
        if num == rules.ryd.framework_updates_field && ctx.cfg.integrations.ryd {
            draft.replace(show_dislikes(val, ctx, o));
        }
        if num == FRAMEWORK_UPDATES {
            let edited = map_at(&draft, &COMMENT, &mut |comment| {
                let mut comment = Draft::new(comment);
                show_channel_names(&mut comment, ctx, o);
                comment.finish()
            });
            draft.replace(edited);
        }
        draft.replace(clean_message_links(&draft, ctx));
        draft.finish().into()
    }
}

/// Decides what plays next. With a list the app follows that, and never looks at the next video named beside it.
fn edit_autoplay(main: &[u8], ctx: &Ctx, stops_autoplay: &mut bool) -> Option<Vec<u8>> {
    let playback = &ctx.cfg.playback;
    if find_path(main, &MUSIC_QUEUE).is_some() {
        return map_at(main, &MUSIC_QUEUE, &mut |queue| {
            let is_song = find_bytes(queue, 5)?.starts_with(b"RDAMVM");
            shorten_mix(queue, if is_song && playback.music_no_auto_mix { 1 } else { playback.autoplay_mix_limit })
        });
    }
    map_field(main, WATCH_COLUMN, |column| {
        if find_path(column, &[2, PLAYLIST_PANEL]).is_some() {
            return map_at(column, &[2, PLAYLIST_PANEL], &mut |list| {
                shorten_mix(list, playback.autoplay_mix_limit)
                    .or_else(|| playback.reverse_playlist.then(|| reverse_list(list)).flatten())
            });
        }
        *stops_autoplay |= playback.disable_autoplay;
        playback.disable_autoplay.then(|| map_at(column, &[3, AUTOPLAY, 1], &mut remove_next_video)).flatten()
    })
}

fn is_endless(list: &[u8]) -> bool {
    fields(list).any(|f| f.number == 5 && f.as_str().is_some_and(is_mix))
}

/// Ends a mix after some videos (2), but not before the current one (27, or 3 where all came along). What loads more (15)
/// goes too.
fn shorten_mix(list: &[u8], limit: u32) -> Option<Vec<u8>> {
    if limit == 0 || !is_endless(list) {
        return None;
    }
    let number = |wanted| fields(list).find(|f| f.number == wanted)?.as_varint();
    let current = number(27).or_else(|| number(3)).unwrap_or(0) as usize;
    let (mut seen, last) = (0, current.max(limit as usize - 1));
    drop_fields(list, |num, _| {
        seen += usize::from(num == 2);
        num == 15 || (num == 2 && seen > last + 1)
    })
}

/// Turns the list around (2), and with it the number of the current video among all of them (3 of 6) and among those that
/// came along (27). The app asks for the list again with every video, so a long one needs no more of it (4, 10 and 15).
fn reverse_list(list: &[u8]) -> Option<Vec<u8>> {
    if is_endless(list) {
        return None;
    }
    let all = decode_fields(list).ok()?;
    let mut videos = all.iter().filter(|f| f.number == 2).rev();
    let count = videos.clone().count() as u64;
    let total = all.iter().find(|f| f.number == 6).and_then(Field::as_varint).unwrap_or(count);
    let from_the_end = |f: &Field, count: u64| {
        let index = count.checked_sub(1 + f.as_varint()?)?;
        Some(Field::varint(f.number, index))
    };
    let reversed = all.iter().filter_map(|f| match f.number {
        2 => videos.next().cloned(),
        3 => from_the_end(f, total).or(Some(f.clone())),
        27 => from_the_end(f, count).or(Some(f.clone())),
        4 | 10 | 15 if count < total => None,
        _ => Some(f.clone()),
    });
    Some(encode_fields(&reversed.collect::<Vec<_>>()))
}

/// Removes the video that would play by itself (fields 2 and 5). The buttons (3 and 4) and repeating one video still work.
fn remove_next_video(set: &[u8]) -> Option<Vec<u8>> {
    const REPEAT_ONE: u64 = 6;
    let repeats_one = fields(set).any(|f| f.number == 1 && f.as_varint() == Some(REPEAT_ONE));
    (!repeats_one).then(|| drop_fields(set, |num, _| matches!(num, 2 | 5))).flatten()
}

fn collapse_panel(panel: &[u8]) -> Option<Vec<u8>> {
    map_field(panel, ENGAGEMENT_PANEL, |state| {
        let is_open = fields(state).any(|f| f.number == 7 && f.as_varint() == Some(2));
        is_open.then(|| set_fields(state, &[Field::varint(7, 1)])).flatten()
    })
}

/// Adds the dislike count to the like count, which is on the button (4 to 6) or next to the views (25 to 27).
fn show_dislikes(updates: &[u8], ctx: &Ctx, o: &mut MutationOutcome) -> Option<Vec<u8>> {
    let (dislikes, ids) = (ctx.enr.ryd_dislikes?, &ctx.rules.ryd);
    let suffix = format!(" · {}", format_compact_count(dislikes));
    let mut hits = 0;
    let edited = map_at(updates, &[1, 1, 3], &mut |payload| {
        edit_fields(payload, |num, entity| {
            let edited = if num == ids.video_like_entity_ext {
                edit_fields(entity, |num, label| match num {
                    4..=6 => append_text(label, 1, &suffix, true).into(),
                    25..=27 => map_field(label, 1, |text| append_text(text, 1, &suffix, false)).into(),
                    _ => Edit::Keep,
                })
            } else if num == ids.legacy_like_entity_ext {
                append_text(entity, 3, &suffix, true)
            } else {
                None
            };
            hits += u64::from(edited.is_some());
            edited.into()
        })
    });
    if hits > 0 {
        o.ryd_injected += hits;
        o.note(format!("ryd:injected({dislikes},hits={hits})"));
    }
    edited
}

fn append_text(buf: &[u8], num: u32, suffix: &str, is_button: bool) -> Option<Vec<u8>> {
    map_field(buf, num, |text| {
        let text = std::str::from_utf8(text).ok().filter(|s| !s.is_empty() && !s.contains(" · "))?;
        // On the button, the two numbers would swap places next to an Arabic or Hebrew word. The app draws numbers
        // and words apart from each other there, so the word needs a mark on both sides.
        let word = is_button.then(|| text.find(|c| ('\u{590}'..='\u{8ff}').contains(&c))).flatten();
        if let Some(word) = word {
            let (number, word) = text.split_at(word);
            return Some(format!("\u{2066}{number}\u{200e}{word}\u{200e}{suffix}\u{2069}").into_bytes());
        }
        Some(format!("{text}{suffix}").into_bytes())
    })
}

/// Formats a number the way YouTube does: 950, 1.2K, 34M.
pub fn format_compact_count(n: u64) -> String {
    for (unit, suffix) in [(1_000_000_000, 'B'), (1_000_000, 'M'), (1_000, 'K')] {
        if n >= unit {
            let (whole, tenths) = (n / unit, n % unit * 10 / unit);
            return if whole >= 10 || tenths == 0 {
                format!("{whole}{suffix}")
            } else {
                format!("{whole}.{tenths}{suffix}")
            };
        }
    }
    n.to_string()
}
