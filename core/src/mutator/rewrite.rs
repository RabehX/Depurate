//! Changes that apply to a whole message tree, whatever kind of response it is in.

use crate::mutator::action_buttons::hide_join_button;
use crate::mutator::ids::*;
use crate::mutator::meta::{endpoint_video_id, is_video_id};
use crate::mutator::{Ctx, Draft, MutationOutcome};
use crate::proto::{
    contains_bytes, decode_fields, drop_fields, edit_fields, encode_fields, fields, has_extension, map_field,
    walk_bytes, Edit, Field,
};

/// An edited message and how many edits it took. `None` means it stays as it was.
type Rewrite = Option<(Vec<u8>, u64)>;

const MAX_PREFETCH_IDS: usize = 8;
/// One page of comments has 20.
const MAX_PREFETCH_HANDLES: usize = 20;

/// The rewrites every page shares.
pub(super) fn apply_common(draft: &mut Draft, collect_ids: bool, ctx: &Ctx, o: &mut MutationOutcome) {
    let cfg = ctx.cfg;
    if cfg.playback.open_shorts_in_player {
        o.shorts_rewritten += draft.apply(open_shorts_in_player(draft));
    }
    if cfg.feed.open_live_avatar_channel {
        draft.replace(open_live_avatar_channels(draft));
    }
    if cfg.feed.hide_join_button {
        draft.apply(hide_join_button(draft));
    }
    if collect_ids && cfg.integrations.restore_original_titles {
        collect_untitled_videos(draft, ctx, o);
    }
    if ctx.policy.strip_onesie {
        o.onesie_stripped += draft.apply(strip_onesie(draft, ctx));
    }
    apply_images(draft, ctx, o);
}

pub(super) fn apply_images(draft: &mut Draft, ctx: &Ctx, o: &mut MutationOutcome) {
    o.dearrow_applied += draft.apply(use_dearrow_thumbnails(draft, ctx.cfg.effective_dearrow_thumb_mode()));
    if ctx.cfg.privacy.bypass_image_region {
        draft.apply(use_global_image_host(draft));
    }
}

pub(super) fn strip_onesie(buf: &[u8], ctx: &Ctx) -> Rewrite {
    let ids = &ctx.rules.player.onesie_fields;
    if ids.is_empty() {
        return None;
    }
    walk_bytes(buf, 48, &[b"initplayback", ONESIE_EXT_TAG], &mut |num, val| {
        if ids.contains(&num) && (num == ONESIE || contains_bytes(val, b"initplayback")) {
            Edit::Drop
        } else {
            descend_if(val.len() > 16)
        }
    })
}

fn descend_if(worth_it: bool) -> Edit {
    if worth_it {
        Edit::Descend
    } else {
        Edit::Keep
    }
}

/// Turns Shorts links into normal video links.
pub fn open_shorts_in_player(buf: &[u8]) -> Rewrite {
    walk_bytes(buf, 40, &[REEL_WATCH_EP_TAG], &mut |num, val| {
        let edited = (num == COMMAND).then(|| shorts_command_to_watch(val)).flatten();
        edited.map_or_else(|| descend_if(val.len() > 8), Edit::Replace)
    })
}

fn shorts_command_to_watch(command: &[u8]) -> Option<Vec<u8>> {
    let mut found = false;
    let mut out = Vec::new();
    for f in fields(command) {
        let video_id = f.as_borrowed_bytes().filter(|_| f.number == REEL_WATCH_ENDPOINT).and_then(endpoint_video_id);
        if let Some(id) = video_id {
            let endpoint = encode_fields(&[Field::borrowed(1, id.as_bytes())]);
            out.push(Field::bytes(WATCH_ENDPOINT, endpoint));
            found = true;
        } else if f.number != ONESIE {
            out.push(f);
        }
    }
    found.then(|| encode_fields(&out))
}

/// Makes the avatar of a live channel open the channel instead of the stream.
pub fn open_live_avatar_channels(buf: &[u8]) -> Option<Vec<u8>> {
    fix_live_avatars(buf, None, 28)
}

fn fix_live_avatars(buf: &[u8], channel: Option<&str>, depth_left: u8) -> Option<Vec<u8>> {
    if depth_left == 0 || !contains_bytes(buf, DECORATED_AVATAR_TAG) {
        return None;
    }
    let nearest = || (buf.len() < 80_000).then(|| first_linked_channel(buf, 25)).flatten();
    let channel = channel.or_else(nearest);
    edit_fields(buf, |num, val| {
        let is_live_avatar = num == DECORATED_AVATAR && has_extension(val, 16);
        let edited = is_live_avatar.then(|| map_field(val, 997, |tap| point_tap_at_channel(tap, channel, 6))).flatten();
        edited.or_else(|| fix_live_avatars(val, channel, depth_left - 1)).into()
    })
}

fn point_tap_at_channel(tap: &[u8], channel: Option<&str>, depth_left: u8) -> Option<Vec<u8>> {
    edit_fields(tap, |num, val| match num {
        COMMAND => point_command_at_channel(val, channel).into(),
        1..=3 if depth_left > 0 => point_tap_at_channel(val, channel, depth_left - 1).into(),
        _ => Edit::Keep,
    })
}

fn point_command_at_channel(command: &[u8], channel: Option<&str>) -> Option<Vec<u8>> {
    let mut changed = false;
    let mut out = decode_fields(command).ok()?;
    for f in &mut out {
        let edited = match (f.number, channel) {
            // Field 3 holds the live stream parameters.
            (BROWSE_ENDPOINT, _) => drop_fields(f.as_bytes()?, |n, params| n == 3 && !params.is_empty()),
            (WATCH_ENDPOINT | REEL_WATCH_ENDPOINT, Some(id)) => {
                Some(encode_fields(&[Field::borrowed(2, id.as_bytes())]))
            }
            _ => None,
        };
        if let Some(endpoint) = edited {
            *f = Field::bytes(BROWSE_ENDPOINT, endpoint);
            changed = true;
        }
    }
    changed.then(|| encode_fields(&out))
}

/// The first channel ID any browse endpoint inside `buf` leads to.
fn first_linked_channel(buf: &[u8], depth_left: u8) -> Option<&str> {
    if depth_left == 0 || !contains_bytes(buf, BROWSE_EP_TAG) {
        return None;
    }
    fields(buf).find_map(|f| match f.as_borrowed_bytes()? {
        endpoint if f.number == BROWSE_ENDPOINT => {
            let ids = fields(endpoint).filter(|f| f.number == 2).filter_map(|f| f.as_str());
            ids.into_iter().find(|id| id.len() == 24 && id.starts_with("UC"))
        }
        val => first_linked_channel(val, depth_left - 1),
    })
}

/// Points thumbnails at DeArrow, or at a plain frame of the video.
pub fn use_dearrow_thumbnails(buf: &[u8], mode: &str) -> Rewrite {
    if mode == "off" {
        return None;
    }
    walk_bytes(buf, 28, &[b"i.ytimg.com/vi/"], &mut |_, val| {
        let Some(path) = strip_url(val, "i.ytimg.com/vi/") else { return Edit::Descend };
        let mut parts = path.split(['/', '?']);
        let (id, file) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let is_frame = ["hq1", "hq2", "hq3"].iter().any(|frame| file.starts_with(frame));
        let url = match mode {
            _ if !is_video_id(id) => return Edit::Keep,
            "video_frame" if is_frame => return Edit::Keep,
            "video_frame" => format!("https://i.ytimg.com/vi/{id}/hq2.jpg"),
            _ => format!("https://dearrow-thumb.ajay.app/api/v1/getThumbnail?videoID={id}&time=0"),
        };
        Edit::Replace(url.into_bytes())
    })
}

/// Loads avatars and banners from the host that is not blocked in some regions.
pub fn use_global_image_host(buf: &[u8]) -> Rewrite {
    walk_bytes(buf, 28, &[b"https://yt3.ggpht.com/"], &mut |_, val| match strip_url(val, "yt3.ggpht.com/") {
        Some(path) => Edit::Replace(format!("https://yt3.googleusercontent.com/{path}").into_bytes()),
        None => Edit::Descend,
    })
}

fn strip_url<'a>(val: &'a [u8], host: &str) -> Option<&'a str> {
    let url = std::str::from_utf8(val).ok()?;
    url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?.strip_prefix(host)
}

pub(super) fn replace_text(buf: &[u8], from: &str, to: &str) -> Option<Vec<u8>> {
    if from.is_empty() || from == to {
        return None;
    }
    let edit = &mut |_, val: &[u8]| {
        if val == from.as_bytes() {
            Edit::Replace(to.into())
        } else {
            descend_if(val.len() > from.len())
        }
    };
    walk_bytes(buf, 24, &[from.as_bytes()], edit).map(|(out, _)| out)
}

/// Shows channel names instead of `@handles`. Unknown handles are reported for fetching.
pub(super) fn show_channel_names(draft: &mut Draft, ctx: &Ctx, o: &mut MutationOutcome) {
    let mode = ctx.cfg.integrations.return_youtube_username.as_str();
    let Some(names) = ctx.lookups.metadata.filter(|_| mode != "off") else { return };
    let unknown = &mut o.uncached.handles;
    let edited = walk_bytes(draft, 20, &[b"@"], &mut |_, val| {
        let Some(handle) = as_handle(val) else { return Edit::Descend };
        if let Some(name) = names.cached_name(handle) {
            let shown = match mode {
                "name_and_handle" => format!("{name} ({handle})"),
                "handle_and_name" => format!("{handle} ({name})"),
                _ => name,
            };
            return Edit::Replace(shown.into_bytes());
        }
        if unknown.len() < MAX_PREFETCH_HANDLES && !unknown.iter().any(|h| h.eq_ignore_ascii_case(handle)) {
            unknown.push(handle.to_owned());
        }
        Edit::Keep
    });
    o.usernames_resolved += draft.apply(edited);
}

fn as_handle(val: &[u8]) -> Option<&str> {
    let is_valid = (4..=35).contains(&val.len())
        && val[0] == b'@'
        && val[1..].iter().all(|&c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'));
    is_valid.then(|| std::str::from_utf8(val).ok()).flatten()
}

fn collect_untitled_videos(buf: &[u8], ctx: &Ctx, o: &mut MutationOutcome) {
    let Some(titles) = ctx.lookups.metadata else { return };
    let mut ids = Vec::new();
    collect_video_ids(buf, &mut ids, 28);
    let missing = ids.into_iter().filter(|id| !titles.knows_title(id)).map(str::to_owned);
    let room = MAX_PREFETCH_IDS.saturating_sub(o.uncached.video_ids.len());
    o.uncached.video_ids.extend(missing.take(room));
}

/// Collects the first dozen different videos linked from `buf`.
fn collect_video_ids<'a>(buf: &'a [u8], ids: &mut Vec<&'a str>, depth_left: u8) {
    if !contains_bytes(buf, WATCH_EP_TAG) {
        return;
    }
    for f in fields(buf) {
        let Some(val) = f.as_borrowed_bytes().filter(|_| ids.len() < 12) else { continue };
        if f.number == WATCH_ENDPOINT {
            ids.extend(endpoint_video_id(val).filter(|id| !ids.contains(id)));
        } else if depth_left > 0 {
            collect_video_ids(val, ids, depth_left - 1);
        }
    }
}
