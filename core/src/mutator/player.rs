//! Edits the player response: ads, overlays, captions, background play, buffering.

use crate::mutator::ids::{PLAYER_OVERLAY_LIST, YOU_THERE_TAG};
use crate::mutator::links::clean_text_links;
use crate::mutator::reel::clean_short;
use crate::mutator::rewrite::apply_images;
use crate::mutator::streaming::edit_streaming_data;
use crate::mutator::watch_next::mutate_watch_next;
use crate::mutator::{meta, Ctx, Draft, MutationOutcome};
use crate::proto::{
    contains_bytes, drop_fields, edit_fields, encode_fields, fields, find_bytes, has_any, has_any_field_id,
    has_extension, map_at, map_field, set_fields, walk_bytes, Edit, Field,
};
use crate::rules::PlayerRules;

const SERVER_INSERTED_ADS: u32 = 182822664;
const PREROLL: u32 = 78958444;
const BUFFER: u32 = 57825011;
const FULLSCREEN_GESTURES: u32 = 262192541;
const PREVIEW_CONTROLS: u32 = 399288314;

pub(super) fn mutate_get_watch(buf: &[u8], ctx: &Ctx, o: &mut MutationOutcome) -> Option<Vec<u8>> {
    let title = meta::from_get_watch(buf, ctx.rules).title.or_else(|| ctx.enr.shown_title.clone());
    map_field(buf, 1, |chunk| {
        edit_fields(chunk, |num, val| match num {
            2 => mutate_player(val, ctx, o).into(),
            3 => mutate_watch_next(val, title.as_deref(), ctx, o).into(),
            9 => clean_short(val, ctx).into(),
            _ => Edit::Keep,
        })
    })
}

/// Removes the "Are you still there?" prompt.
pub(super) fn mutate_heartbeat(buf: &[u8], ctx: &Ctx, o: &mut MutationOutcome) -> Option<Vec<u8>> {
    if !ctx.cfg.playback.disable_continue_watching {
        return None;
    }
    let prompt = ctx.rules.player.you_there_ext;
    let (edited, _) = walk_bytes(buf, 12, &[YOU_THERE_TAG], &mut |num, val| {
        if num == prompt || has_extension(val, prompt) {
            Edit::Drop
        } else {
            Edit::Descend
        }
    })?;
    o.note("heartbeat:strip_you_there");
    Some(edited)
}

pub(super) fn mutate_player(buf: &[u8], ctx: &Ctx, o: &mut MutationOutcome) -> Option<Vec<u8>> {
    if let Some((watched, limit)) = ctx.enr.daily_limit_blocked {
        o.note(format!("pr:daily_limit({watched}/{limit})"));
        return block_playback(buf, &format!("Daily limit reached ({watched}/{limit} videos) - Depurate"));
    }
    let (cfg, rules) = (ctx.cfg, &ctx.rules.player);
    let channel = meta::from_player(buf, ctx.rules).channel_id;
    let is_trusted = channel.is_some_and(|id| cfg.is_channel_whitelisted(&id));
    let blocks_ads = cfg.playback.block_ads && !is_trusted;
    let blocks_promos = cfg.feed.hide_premium_promos || ctx.blocks_any_ads();
    let you_there = [rules.you_there_ext];
    let removals: [(bool, &[u32], &[u32], &str); 4] = [
        (cfg.playback.disable_continue_watching, &[], &you_there, "pr:strip_you_there"),
        (cfg.feed.hide_endscreen_cards, &rules.endscreen_fields, &rules.endscreen_extensions, "pr:strip_endscreen"),
        (cfg.feed.hide_info_cards, &rules.infocard_fields, &rules.infocard_extensions, "pr:strip_infocards"),
        (
            cfg.feed.hide_channel_watermark,
            &rules.annotations_fields,
            &rules.annotations_extensions,
            "pr:strip_watermark",
        ),
    ];
    let mut ads = 0;
    let edited = edit_fields(buf, |num, val| {
        let is_one_of = |fields: &[u32], extensions: &[u32]| fields.contains(&num) || has_any_field_id(val, extensions);
        if blocks_ads && is_one_of(&rules.ad_fields, &rules.ad_extensions) {
            ads += 1;
            return Edit::Drop;
        }
        if blocks_promos && rules.promo_message_fields.contains(&num) && is_premium_promo(val) {
            o.note("pr:strip_promo_msg");
            return Edit::Drop;
        }
        for (enabled, fields, extensions, note) in removals {
            if enabled && is_one_of(fields, extensions) {
                o.note(note);
                return Edit::Drop;
            }
        }
        if num == rules.player_config_field {
            edit_player_config(val, blocks_ads, ctx, o).into()
        } else if num == rules.playability_field && cfg.plays_in_background() {
            o.note("pr:bg_play");
            allow_background_play(val, rules).into()
        } else if num == rules.streaming_data_field {
            edit_streaming_data(val, ctx, o).into()
        } else if num == rules.captions_field {
            edit_captions(val, ctx, o).into()
        } else if num == rules.video_details_field {
            edit_video_details(val, ctx, o).into()
        } else if cfg.feed.hide_channel_watermark {
            let is_watermark = |_, overlay: &[u8]| contains_bytes(overlay, b"featured_channel_watermark");
            map_field(val, PLAYER_OVERLAY_LIST, |overlays| drop_fields(overlays, is_watermark)).into()
        } else {
            Edit::Keep
        }
    });
    o.ads_blocked += ads;
    o.note_count("pr:ads_blocked", ads);
    let mut draft = Draft::new(buf);
    draft.replace(edited);
    apply_images(&mut draft, ctx, o);
    draft.finish()
}

fn is_premium_promo(message: &[u8]) -> bool {
    has_any(message, &[b"mealbar_promo", b"SPunlimited", b"gstatic.com/youtube/img/promos/"])
}

/// Replaces the playability status with an error and removes the streams.
fn block_playback(player: &[u8], reason: &str) -> Option<Vec<u8>> {
    let status = encode_fields(&[Field::varint(1, 2), Field::borrowed(2, reason.as_bytes())]);
    let without_streams = drop_fields(player, |num, _| num == 4);
    set_fields(without_streams.as_deref().unwrap_or(player), &[Field::bytes(2, status)]).or(without_streams)
}

fn allow_background_play(status: &[u8], rules: &PlayerRules) -> Option<Vec<u8>> {
    let on = [Field::varint(1, 1)];
    let allowed = |field, ext| Field::bytes(field, encode_fields(&[Field::bytes(ext, encode_fields(&on))]));
    let mut draft = Draft::new(status);
    draft.replace(set_fields(&draft, &[allowed(rules.bg_field, rules.bg_ext)]));
    let miniplayer = [rules.miniplayer_field, rules.miniplayer_ext];
    draft.replace(if has_extension(status, rules.miniplayer_field) {
        map_at(&draft, &miniplayer, &mut |flag| set_fields(flag, &on))
    } else {
        set_fields(&draft, &[allowed(rules.miniplayer_field, rules.miniplayer_ext)])
    });
    draft.finish()
}

fn edit_player_config(config: &[u8], blocks_ads: bool, ctx: &Ctx, o: &mut MutationOutcome) -> Option<Vec<u8>> {
    let playback = &ctx.cfg.playback;
    let mut draft = Draft::new(config);
    if blocks_ads {
        if draft.replace(drop_fields(&draft, |num, _| num == SERVER_INSERTED_ADS)) {
            o.note("pr:strip_dai");
        }
        let is_on = |preroll| fields(preroll).any(|f| f.number == 19 && f.as_varint() == Some(1));
        let turn_off = |preroll| is_on(preroll).then(|| set_fields(preroll, &[Field::varint(19, 0)])).flatten();
        if draft.replace(map_field(&draft, PREROLL, turn_off)) {
            o.note("pr:no_preroll_prebuf");
        }
    }
    let buffer = u64::from(playback.playback_buffer_ms);
    let resume_at = (buffer / 3).max(2000);
    let mut change = |is_on, extension, values: &[(u32, u64)], note: &str| {
        if is_on && draft.replace(set_in_extension(&draft, extension, values)) {
            o.note(note);
        }
    };
    change(buffer > 0, BUFFER, &[(7, resume_at), (8, buffer), (70, buffer)], &format!("pr:buffer={buffer}ms"));
    change(playback.disable_fullscreen_gestures, FULLSCREEN_GESTURES, &[(1, 0), (2, 0)], "pr:no_fs_gestures");
    change(playback.feed_preview_controls, PREVIEW_CONTROLS, &[(1, 1), (2, 1)], "pr:feed_preview_ctrl");
    draft.finish()
}

/// Sets numbers inside an extension, adding the extension when it is missing.
fn set_in_extension(buf: &[u8], extension: u32, values: &[(u32, u64)]) -> Option<Vec<u8>> {
    let values: Vec<Field> = values.iter().map(|&(num, value)| Field::varint(num, value)).collect();
    if has_extension(buf, extension) {
        map_field(buf, extension, |current| set_fields(current, &values))
    } else {
        set_fields(buf, &[Field::bytes(extension, encode_fields(&values))])
    }
}

// How captions start. The app remembers when the viewer turned them on or off by hand.
const CAPTIONS_OFF: u64 = 1;
const CAPTIONS_ON: u64 = 3;

/// Selects the preferred caption track, or stops captions from turning on by themselves.
fn edit_captions(captions: &[u8], ctx: &Ctx, o: &mut MutationOutcome) -> Option<Vec<u8>> {
    let playback = &ctx.cfg.playback;
    let languages = [&playback.preferred_caption_lang, &playback.secondary_caption_lang];
    let edited = map_field(captions, ctx.rules.player.captions_ext, |list| {
        let track = languages.into_iter().find_map(|lang| find_caption_track(list, lang));
        if track.is_none() && !playback.disable_auto_captions {
            return None;
        }
        let start = Field::varint(11, if track.is_some() { CAPTIONS_ON } else { CAPTIONS_OFF });
        let updates: Vec<Field> = track.map(|index| Field::varint(3, index)).into_iter().chain([start]).collect();
        map_field(list, 2, |defaults| set_fields(defaults, &updates))
    })?;
    let has_choice = languages.iter().any(|lang| !lang.trim().is_empty());
    o.note(if has_choice { "pr:captions" } else { "pr:disable_auto_captions" });
    Some(edited)
}

/// Index of the track in this language. Written captions win over generated ones.
fn find_caption_track(list: &[u8], language: &str) -> Option<u64> {
    let language = language.trim().to_ascii_lowercase();
    if language.is_empty() {
        return None;
    }
    let text = |track, num| find_bytes(track, num).map(String::from_utf8_lossy).unwrap_or_default();
    let is_match = |track| {
        let code = text(track, 4).to_ascii_lowercase();
        code.strip_prefix(&language).is_some_and(|region| region.is_empty() || region.starts_with(['-', '_']))
    };
    let tracks = || {
        let tracks = fields(list).filter(|f| f.number == 1).filter_map(|f| f.as_borrowed_bytes());
        (0..).zip(tracks).filter(|(_, track)| is_match(track))
    };
    let written = tracks().find(|(_, track)| !text(track, 3).starts_with("a."));
    written.or_else(|| tracks().next()).map(|(index, _)| index)
}

fn edit_video_details(details: &[u8], ctx: &Ctx, o: &mut MutationOutcome) -> Option<Vec<u8>> {
    let privacy = &ctx.cfg.privacy;
    edit_fields(details, |num, val| match (num, ctx.new_title()) {
        (15, Some((title, is_dearrow))) if val != title.as_bytes() => {
            if is_dearrow {
                o.dearrow_applied += 1;
                o.note("pr:dearrow_title");
            } else {
                o.titles_restored += 1;
                o.note("pr:original_title");
            }
            Edit::Replace(title.into())
        }
        (21, _) if privacy.bypass_link_redirects || privacy.sanitize_share_links => {
            let Ok(description) = std::str::from_utf8(val) else { return Edit::Keep };
            let cleaned = clean_text_links(description, privacy.bypass_link_redirects, privacy.sanitize_share_links);
            (cleaned != description).then(|| cleaned.into_bytes()).into()
        }
        _ => Edit::Keep,
    })
}
