//! Edits what the app sends: device details, app version, start page, and the formats it wants.

use crate::config::{Config, PlaybackConfig};
use crate::mutator::Wanted;
use crate::proto::{edit_fields, encode_fields, fields, map_field, set_fields, Edit, Field};

const PLAYER: &str = "/youtubei/v1/player";
const GET_WATCH: &str = "/youtubei/v1/get_watch";
/// Asks for the next part of a video.
pub const STREAM: &str = "/videoplayback";
const HOME_PATHS: [&str; 2] = ["/youtubei/v1/browse", "/youtubei/v1/streaming_browse"];

const VP9: u64 = 4;
const AV1: u64 = 8;

/// The edits that apply to one kind of request.
struct Plan<'a> {
    cfg: &'a Config,
    path: &'a str,
    form_factor: Option<u64>,
    app_version: Option<&'a str>,
    /// Change the list of formats the device claims to play.
    device_formats: bool,
    /// Say that the viewer already accepted the content warning.
    accept_warning: bool,
    start_page: bool,
}

impl<'a> Plan<'a> {
    fn new(path: &'a str, cfg: &'a Config) -> Option<Self> {
        let playback = &cfg.playback;
        let is_watch = matches!(path, GET_WATCH | PLAYER);
        let is_home = HOME_PATHS.contains(&path);
        // The navigation bar changes shape with the form factor, so its own request keeps the real one.
        let is_guide = path == "/youtubei/v1/guide";
        let is_other = matches!(path, "/youtubei/v1/search" | "/youtubei/v1/next");
        if !(is_watch || is_home || is_guide || is_other) {
            return None;
        }
        let version = playback.spoof_app_version.trim();
        let plan = Self {
            cfg,
            path,
            form_factor: form_factor_id(&cfg.feed.form_factor).filter(|_| !is_guide),
            app_version: Some(version).filter(|v| !v.is_empty()),
            device_formats: is_watch && (playback.spoof_4k_dimensions || playback.disable_vp9 || playback.disable_av1),
            accept_warning: is_watch && playback.skip_content_warning,
            start_page: is_home
                && [&b"FEwhat_to_watch"[..], b"FEmusic_home"].iter().any(|home| start_page(home, cfg).is_some()),
        };
        let edits_client = plan.form_factor.is_some() || plan.app_version.is_some() || plan.device_formats;
        (edits_client || plan.accept_warning || plan.start_page).then_some(plan)
    }
}

fn form_factor_id(name: &str) -> Option<u64> {
    match name {
        "phone" => Some(1),
        "tablet" => Some(2),
        "automotive" => Some(3),
        _ => None,
    }
}

/// Replacement for an app's home page. Each app has its own home ID and its own setting.
fn start_page(home_id: &[u8], cfg: &Config) -> Option<&'static str> {
    match (home_id, cfg.feed.start_page.as_str(), cfg.feed.music_start_page.as_str()) {
        (b"FEwhat_to_watch", "subscriptions", _) => Some("FEsubscriptions"),
        (b"FEwhat_to_watch", "library", _) => Some("FElibrary"),
        (b"FEwhat_to_watch", "history", _) => Some("FEhistory"),
        (b"FEwhat_to_watch", "watch_later", _) => Some("VLWL"),
        (b"FEmusic_home", _, "explore") => Some("FEmusic_explore"),
        (b"FEmusic_home", _, "library") => Some("FEmusic_library_landing"),
        (b"FEmusic_home", _, "liked") => Some("FEmusic_liked_videos"),
        _ => None,
    }
}

pub fn needs_outgoing_request_mutation(path: &str, cfg: &Config) -> bool {
    path == STREAM || Plan::new(path, cfg).is_some()
}

/// Edits one request. The start page only changes on a cold start, so later visits to Home work.
pub fn mutate_outgoing_request(path: &str, buf: &[u8], cfg: &Config, is_cold_start: bool) -> Option<Vec<u8>> {
    let plan = Plan::new(path, cfg)?;
    let accept_warning = [Field::varint(3, 1), Field::varint(5, 1)];
    let edited = edit_fields(buf, |num, val| match num {
        1 => map_field(val, 1, |client| edit_client(client, &plan)).into(),
        2 if plan.path == GET_WATCH && plan.accept_warning => set_fields(val, &accept_warning).into(),
        2 if plan.start_page && is_cold_start => start_page(val, cfg).map(|id| id.as_bytes().to_vec()).into(),
        _ => Edit::Keep,
    });
    if plan.path == PLAYER && plan.accept_warning {
        return set_fields(edited.as_deref().unwrap_or(buf), &accept_warning).or(edited);
    }
    edited
}

/// Asks the server of a video for the formats that the settings allow, the way the app does it when the user picks
/// one by hand. What the user picked stays.
pub fn choose_formats(buf: &[u8], playback: &PlaybackConfig, wanted: &Wanted) -> Option<Vec<u8>> {
    const VIDEO: u32 = 17;
    const EVEN_LOUDNESS: u32 = 46;
    const TRACK: u32 = 69;
    let has = |message, number| fields(message).any(|f| f.number == number);
    let edited = map_field(buf, 1, |state| {
        let evens_loudness = playback.disable_drc_audio && has(state, EVEN_LOUDNESS);
        let track = wanted.track.as_ref().filter(|_| !has(state, TRACK));
        let mut updates = Vec::new();
        updates.extend(evens_loudness.then(|| Field::varint(EVEN_LOUDNESS, 0)));
        updates.extend(track.map(|track| Field::borrowed(TRACK, track.as_bytes())));
        set_fields(state, &updates)
    });
    if wanted.videos.is_empty() || has(buf, VIDEO) {
        return edited;
    }
    let videos: Vec<_> = wanted.videos.iter().map(|name| Field::borrowed(VIDEO, name)).collect();
    Some([edited.as_deref().unwrap_or(buf), &encode_fields(&videos)].concat())
}

fn edit_client(client: &[u8], plan: &Plan) -> Option<Vec<u8>> {
    let formats = plan.device_formats.then(|| map_field(client, 110, |f| edit_formats(f, plan.cfg))).flatten();
    let mut updates = Vec::new();
    updates.extend(plan.form_factor.map(|id| Field::varint(46, id)));
    updates.extend(plan.app_version.map(|version| Field::borrowed(17, version.as_bytes())));
    if plan.device_formats && plan.cfg.playback.spoof_4k_dimensions {
        updates.extend([(37, 1440), (38, 2560), (55, 1440), (56, 2560)].map(|(num, px)| Field::varint(num, px)));
    }
    set_fields(formats.as_deref().unwrap_or(client), &updates).or(formats)
}

fn edit_formats(formats: &[u8], cfg: &Config) -> Option<Vec<u8>> {
    let is_blocked = |format: &[u8]| {
        let codec = fields(format).find(|f| f.number == 1).and_then(|f| f.as_varint());
        (cfg.playback.disable_vp9 && codec == Some(VP9)) || (cfg.playback.disable_av1 && codec == Some(AV1))
    };
    // A device without any video format cannot play at all.
    let leaves_some =
        fields(formats).filter(|f| f.number == 1).filter_map(|f| f.as_borrowed_bytes()).any(|f| !is_blocked(f));
    edit_fields(formats, |num, format| match num {
        1 if leaves_some && is_blocked(format) => Edit::Drop,
        1 if cfg.playback.spoof_4k_dimensions => {
            set_fields(format, &[Field::varint(3, 2160), Field::varint(4, 3840)]).into()
        }
        _ => Edit::Keep,
    })
}
