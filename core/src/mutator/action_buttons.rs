//! Hides buttons and cards under the video: Share, Remix, Download, Join, and the like.

use crate::config::Config;
use crate::mutator::ids::*;
use crate::mutator::reel::has_nested;
use crate::proto::{
    contains_bytes, drop_fields, edit_fields, fields, find_bytes, has_any, has_extension, map_at, map_field,
    walk_bytes, Edit,
};

const BUTTON_WRAPPERS: [u32; 5] = [1, 2, 5, 10, ICON];
const ICON: u32 = 461054335;

const ICON_THANKS: u64 = 148;
const ICON_DOWNLOAD: u64 = 150;
const ICON_SHARE: u64 = 251;

/// The cards under the video that the viewer swipes through, and some of their kinds.
const CARDS: u32 = 408379376;
const CARD_ASK: u64 = 3;
const CARD_LIVE_CHAT: u64 = 4;
const CARD_MEMBERSHIP: u64 = 24;

/// The link to related videos in the fullscreen bar.
const MORE_VIDEOS: u32 = 8;

const JOIN_BUTTON: &[u8] = b"sponsorships-button";
const CHANNEL_ROW: u32 = 1107;
const CHANNEL_HEADER: u32 = 1610;

pub fn hide_action_buttons(part: &[u8], cfg: &Config) -> Option<Vec<u8>> {
    let feed = &cfg.feed;
    let hides_related = feed.hide_related_videos || cfg.is_focus_active();
    let hides_more = hides_related || feed.hide_comments || feed.hide_join_button || feed.hide_live_chat;
    if !hides_more && !cfg.has_any_action_button_hidden() {
        return None;
    }
    let is_hidden = |button: &[u8]| hides_button(button, cfg);
    let drop_first = |bar: &[u8]| drop_buttons(bar, 1, false, &is_hidden);
    let edit = &mut |num, val: &[u8]| match num {
        // Newer versions of the app wrap the bar once more.
        389155117 => {
            map_field(val, 17, drop_first).or_else(|| map_at(val, &[18, 37057], &mut |bar| drop_first(bar))).into()
        }
        CARDS => map_field(val, 1, |cards| drop_cards(cards, cfg)).into(),
        2185 => drop_buttons(val, 1, has_extension(val, 6), &is_hidden).into(),
        MENU_BUTTON => drop_fields(val, |_, button| is_hidden(button)).into(),
        FULLSCREEN_BAR => edit_fullscreen_bar(val, hides_related, &is_hidden).into(),
        1 | 5 | 7 | 17 | 49399797 | ITEM_SECTION | WATCH_COLUMN | 216561405 | LOCKUP => Edit::Descend,
        PLAYER_OVERLAYS | 37 => Edit::Descend,
        _ if ELEMENT_WRAPPERS.contains(&num) => Edit::Descend,
        _ => Edit::Keep,
    };
    walk_bytes(part, 24, &[], edit).map(|(out, _)| out)
}

fn edit_fullscreen_bar(bar: &[u8], hides_related: bool, is_hidden: &dyn Fn(&[u8]) -> bool) -> Option<Vec<u8>> {
    edit_fields(bar, |num, slot| match find_bytes(slot, 15).filter(|_| num == 10) {
        None if num == MORE_VIDEOS && hides_related => Edit::Drop,
        // The menu holds copies of the other buttons, so it would match as well.
        Some(button) if has_extension(button, MENU_BUTTON) => {
            map_at(slot, &[15, MENU_BUTTON], &mut |menu| drop_fields(menu, |_, item| is_hidden(item))).into()
        }
        Some(button) if is_hidden(button) => Edit::Drop,
        _ => Edit::Keep,
    })
}

/// Removes the buttons (fields numbered `num`) that match. With `keeps_one`, the first button
/// stays when all of them would go.
pub(super) fn drop_buttons(
    bar: &[u8],
    num: u32,
    keeps_one: bool,
    is_hidden: &dyn Fn(&[u8]) -> bool,
) -> Option<Vec<u8>> {
    let mut buttons = fields(bar).filter(|f| f.number == num).filter_map(|f| f.as_borrowed_bytes());
    let mut spares_next = keeps_one && buttons.all(is_hidden);
    drop_fields(bar, |n, button| n == num && is_hidden(button) && !std::mem::take(&mut spares_next))
}

/// A card (2) and its tab (1) both say which kind they are.
fn drop_cards(cards: &[u8], cfg: &Config) -> Option<Vec<u8>> {
    drop_fields(cards, |num, val| {
        let kind_field = match num {
            1 => 7,
            2 => 15,
            _ => return false,
        };
        fields(val).filter(|f| f.number == kind_field).any(|f| match f.as_varint() {
            Some(CARD_ASK) => cfg.feed.hide_action_ask,
            Some(CARD_LIVE_CHAT) => cfg.feed.hide_live_chat,
            Some(CARD_MEMBERSHIP) => cfg.feed.hide_join_button,
            _ => false,
        })
    })
}

/// Removes the Join button beside Subscribe, on the watch page and on channel pages.
pub(super) fn hide_join_button(page: &[u8]) -> Option<(Vec<u8>, u64)> {
    walk_bytes(page, 40, &[JOIN_BUTTON], &mut |num, val| match num {
        CHANNEL_ROW | CHANNEL_HEADER => drop_fields(val, |_, button| contains_bytes(button, JOIN_BUTTON)).into(),
        FRAMEWORK_UPDATES => Edit::Keep,
        _ => Edit::Descend,
    })
}

fn hides_button(button: &[u8], cfg: &Config) -> bool {
    let f = &cfg.feed;
    let opens = |command| has_nested(button, command, &BUTTON_WRAPPERS, 8);
    (f.hide_action_clip && opens(490025863))
        || (f.hide_action_download && (opens(33561776) || has_icon(button, ICON_DOWNLOAD, 6)))
        || (f.hide_action_save && opens(484598023))
        || (f.hide_action_remix
            && has_any(button, &[b"yt_outline_youtube_shorts_plus", b"yt_outline_experimental_remix"]))
        || (f.hide_action_thanks
            && (has_any(button, &[b"yt_outline_experimental_dollar_sign_heart", b"yt_outline_dollar_sign_heart"])
                || has_icon(button, ICON_THANKS, 6)))
        || (f.hide_action_share
            && (has_any(button, &[b"yt_outline_experimental_share", b"yt_outline_share"])
                || has_icon(button, ICON_SHARE, 6)))
        || (f.hide_comments && contains_bytes(button, b"comment-item-section"))
        || (f.hide_action_ask && has_any(button, &[b"PAyouchat", b"yt_fill_experimental_spark", b"yt_fill_spark"]))
        || (f.hide_action_hype && has_any(button, &[b"yt_outline_experimental_hype", b"yt_outline_star_shooting"]))
}

fn has_icon(buf: &[u8], icon: u64, depth_left: u8) -> bool {
    fields(buf).any(|f| {
        let Some(val) = f.as_borrowed_bytes() else { return false };
        match f.number {
            ICON => fields(val).any(|f| f.number == 1 && f.as_varint() == Some(icon)),
            1 | 2 | 5 | 10 => depth_left > 0 && has_icon(val, icon, depth_left - 1),
            _ => false,
        }
    })
}
