//! Reads the small overlays on a video's thumbnail: watch progress and duration.

use crate::mutator::ids::*;
use crate::proto::{fields, find_bytes, find_path};

/// Extensions that can carry those overlays.
pub(super) const OVERLAY_HOLDERS: [u32; 4] = [VIDEO, VIDEO_IN_CONTEXT, VIDEO_THUMBNAIL, LOCKUP];

pub fn watch_progress_pct(item: &[u8]) -> Option<f32> {
    find_in_video(item, 10, thumbnail_progress, lockup_progress)
}

pub fn video_duration_secs(item: &[u8]) -> Option<u64> {
    find_in_video(item, 10, thumbnail_duration, lockup_duration)
}

type Read<T> = fn(&[u8]) -> Option<T>;

/// Walks down to the video inside a feed item and reads one of its two thumbnail layouts.
fn find_in_video<T>(item: &[u8], depth_left: u8, thumbnail: Read<T>, lockup: Read<T>) -> Option<T> {
    fields(item).find_map(|f| {
        let val = f.as_borrowed_bytes()?;
        match f.number {
            VIDEO => find_path(val, &[18, 1, 1]).and_then(thumbnail),
            VIDEO_IN_CONTEXT => find_path(val, &[25, 1, 1]).and_then(thumbnail),
            VIDEO_THUMBNAIL => find_path(val, &[1, 1]).and_then(thumbnail),
            LOCKUP => lockup(val),
            1 | 2 | 3 | 5 | 232971251 | ELEMENT | 172660663 | 168777401 if depth_left > 0 => {
                find_in_video(val, depth_left - 1, thumbnail, lockup)
            }
            _ => None,
        }
    })
}

/// Live and upcoming streams have neither progress nor a duration.
fn is_live_thumbnail(thumb: &[u8]) -> bool {
    fields(thumb).any(|f| matches!(f.number, 7 | 8) && f.as_varint() == Some(1))
}

fn thumbnail_progress(thumb: &[u8]) -> Option<f32> {
    let watched = fields(thumb).filter(|f| f.number == 5).last()?.as_f32()?;
    (watched > 0.0 && watched <= 1.0 && !is_live_thumbnail(thumb)).then_some(watched * 100.0)
}

fn thumbnail_duration(thumb: &[u8]) -> Option<u64> {
    let text = fields(thumb).filter(|f| f.number == 2).last()?.as_str()?;
    parse_duration(text).filter(|_| !is_live_thumbnail(thumb))
}

fn lockup_overlays(lockup: &[u8]) -> impl Iterator<Item = &[u8]> {
    let thumb = find_path(lockup, &[1, 8179, 2, 1036]).unwrap_or(&[]);
    fields(thumb).filter(|f| f.number == 2).filter_map(|f| f.as_borrowed_bytes())
}

fn progress_bar(holder: &[u8]) -> Option<f32> {
    let bar = find_path(holder, &[1214, 2, 1222])?;
    fields(bar).find(|f| f.number == 1)?.as_f32().filter(|&v| v > 0.0)
}

fn lockup_progress(lockup: &[u8]) -> Option<f32> {
    // The bar directly on the lockup may be a fraction; the one in the overlay list is a percentage.
    let direct = find_bytes(lockup, 1).and_then(progress_bar).map(|v| if v <= 1.0 { v * 100.0 } else { v });
    direct.or_else(|| lockup_overlays(lockup).find_map(progress_bar))
}

fn lockup_duration(lockup: &[u8]) -> Option<u64> {
    lockup_overlays(lockup).find_map(|overlay| {
        [(1214, 4), (1295, 1)].into_iter().find_map(|(kind, badge)| {
            fields(find_bytes(overlay, kind)?).filter(|f| f.number == badge).find_map(|f| {
                let text = find_path(f.as_borrowed_bytes()?, &[1128, 2])?;
                parse_duration(std::str::from_utf8(text).ok()?)
            })
        })
    })
}

/// Parses `m:ss` and `h:mm:ss`.
pub fn parse_duration(text: &str) -> Option<u64> {
    let mut parts = text.trim().split(':').map(|part| {
        let is_number = (1..=3).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
        part.parse::<u64>().ok().filter(|_| is_number)
    });
    let (first, second) = (parts.next()??, parts.next()??);
    let third = parts.next();
    let secs = match third {
        None if second < 60 => first * 60 + second,
        Some(Some(third)) if second < 60 && third < 60 => first * 3600 + second * 60 + third,
        _ => return None,
    };
    (secs > 0 && parts.next().is_none()).then_some(secs)
}
