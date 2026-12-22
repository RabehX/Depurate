//! Chooses which audio and video formats the player is offered.

use std::fmt;

use crate::config::PlaybackConfig;
use crate::mutator::{Ctx, MutationOutcome};
use crate::proto::{edit_fields, encode_fields, fields, map_field, set_fields, Edit, Field};
use crate::rules::PlayerRules;

const AUDIO_TRACK: u32 = 28;
/// Old formats with audio and video in one file.
const MUXED_FORMAT: u32 = 2;
/// The address of a server that chooses the formats itself, instead of the app.
const CHOOSING_SERVER: u32 = 15;

type FormatTest = fn(&Format) -> bool;

/// What to ask for when a server chooses the formats of a video itself.
#[derive(Clone, Default)]
pub struct Wanted {
    /// The name of the stream, which is part of its address.
    pub stream: String,
    /// The original track, if there are others.
    pub track: Option<String>,
    /// The names of the videos that the settings allow. Empty when they allow all.
    pub videos: Vec<Vec<u8>>,
}

/// For the debug log, which people share. So it does not say which video it is.
impl fmt::Debug for Wanted {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "track {:?}, {} videos", self.track, self.videos.len())
    }
}

/// The name of a stream, from its address, if the server chooses the formats.
pub fn stream_chosen_by_server(address: &str) -> Option<&str> {
    let mut parts = address.split(['?', '&']);
    parts.clone().find(|part| *part == "sabr=1")?;
    parts.find_map(|part| part.strip_prefix("id="))
}

#[derive(Default)]
struct Format<'a> {
    itag: u64,
    modified: u64,
    tags: &'a [u8],
    is_audio: bool,
    is_video: bool,
    height: u32,
    is_av1: bool,
    is_vp9: bool,
    is_hdr: bool,
    /// Audio with its loudness evened out.
    is_drc: bool,
    track: Option<&'a str>,
    is_original: bool,
    is_dub: bool,

    is_dropped: bool,
    set_default: Option<bool>,
}

impl<'a> Format<'a> {
    fn read(buf: &'a [u8], rules: &PlayerRules) -> Self {
        let mut format = Self::default();
        let (mut mime, mut quality) = (String::new(), "");
        for f in fields(buf) {
            match f.number {
                1 => format.itag = f.as_varint().unwrap_or(0),
                5 => mime = f.as_str().unwrap_or("").to_ascii_lowercase(),
                8 => format.height = f.as_varint().unwrap_or(0) as u32,
                11 => format.modified = f.as_varint().unwrap_or(0),
                23 => format.tags = f.as_borrowed_bytes().unwrap_or(&[]),
                26 => quality = f.as_str().unwrap_or(""),
                AUDIO_TRACK => format.read_track(f.as_borrowed_bytes().unwrap_or(&[])),
                49 => format.is_drc = true,
                _ => {}
            }
        }
        let has = |codecs: &[&str]| codecs.iter().any(|codec| mime.contains(codec));
        format.is_audio = mime.starts_with("audio/");
        format.is_video = mime.starts_with("video/");
        format.is_av1 = has(&["av01"]);
        format.is_vp9 = has(&["vp09", "vp9"]) || rules.vp9_itags.contains(&format.itag);
        format.is_hdr =
            has(&["pq", "hlg", "bt2020"]) || quality.contains("HDR") || rules.hdr_itags.contains(&format.itag);
        format
    }

    /// What the app and the server call this format when they talk about it.
    fn name(&self) -> Vec<u8> {
        let tags = (!self.tags.is_empty()).then(|| Field::borrowed(3, self.tags));
        let numbers = [Field::varint(1, self.itag), Field::varint(2, self.modified)];
        encode_fields(&numbers.into_iter().chain(tags).collect::<Vec<_>>())
    }

    fn read_track(&mut self, track: &'a [u8]) {
        for f in fields(track) {
            match (f.number, f.as_str()) {
                (4, Some(name)) => self.is_original |= name.to_ascii_lowercase().contains("original"),
                (5, Some(id)) if !id.is_empty() => {
                    self.track = Some(id);
                    self.is_original |= id.ends_with(".4");
                    self.is_dub |= id.ends_with(".3");
                }
                (7, _) => self.is_dub |= f.as_varint() == Some(1),
                _ => {}
            }
        }
    }
}

pub(super) fn edit_streaming_data(buf: &[u8], ctx: &Ctx, o: &mut MutationOutcome) -> Option<Vec<u8>> {
    let rules = &ctx.rules.player;
    let payloads =
        fields(buf).filter(|f| f.number == rules.adaptive_format_field).filter_map(|f| f.as_borrowed_bytes());
    let mut choice = Choice { formats: payloads.map(|b| Format::read(b, rules)).collect(), notes: Vec::new() };
    choice.pick_audio(&ctx.cfg.playback);
    let is_audio_only = choice.pick_video(&ctx.cfg.playback, fields(buf).filter(|f| f.number == MUXED_FORMAT).count());

    if let Some(address) = fields(buf).find(|f| f.number == CHOOSING_SERVER) {
        let stream = address.as_str().and_then(stream_chosen_by_server).unwrap_or_default().to_owned();
        o.wanted = Some(Wanted { stream, ..choice.leave_to_server() });
    }

    let mut formats = choice.formats.iter();
    let edited = edit_fields(buf, |num, val| match num {
        MUXED_FORMAT if is_audio_only => Edit::Drop,
        _ if num != rules.adaptive_format_field => Edit::Keep,
        _ => match formats.next() {
            Some(Format { is_dropped: true, .. }) => Edit::Drop,
            Some(Format { set_default: Some(on), .. }) => {
                let default = [Field::varint(6, u64::from(*on))];
                map_field(val, AUDIO_TRACK, |track| set_fields(track, &default)).into()
            }
            _ => Edit::Keep,
        },
    });
    if edited.is_some() && choice.notes.is_empty() {
        choice.notes.push("audio:default_original".into());
    }
    o.notes.append(&mut choice.notes);
    edited
}

struct Choice<'a> {
    formats: Vec<Format<'a>>,
    notes: Vec<String>,
}

impl<'a> Choice<'a> {
    fn offered(&self) -> impl Iterator<Item = &Format<'a>> {
        self.formats.iter().filter(|f| !f.is_dropped)
    }

    fn drop_where(&mut self, test: impl Fn(&Format) -> bool) -> usize {
        let doomed = self.formats.iter_mut().filter(|f| !f.is_dropped && test(f));
        doomed.map(|f| f.is_dropped = true).count()
    }

    fn drop_videos(&mut self, label: &str, extra: usize, test: impl Fn(&Format) -> bool) {
        let dropped = extra + self.drop_where(|f| f.is_video && test(f));
        if dropped > 0 {
            self.notes.push(format!("video:{label}{dropped})"));
        }
    }

    /// Puts the formats back into the list, and says which ones to ask the server for instead. The server may send
    /// any of them, and the app cannot play one that is missing from the list. Without any video in the list, the
    /// app asks for sound only.
    fn leave_to_server(&mut self) -> Wanted {
        let is_limited = self.formats.iter().any(|f| f.is_video && f.is_dropped);
        let videos: Vec<_> = self.offered().filter(|f| f.is_video && is_limited).map(Format::name).collect();
        let is_audio_only = is_limited && videos.is_empty();
        for f in self.formats.iter_mut().filter(|f| !(f.is_video && is_audio_only)) {
            f.is_dropped = false;
        }
        let original = self.formats.iter().filter(|f| f.set_default == Some(true)).find_map(|f| f.track);
        Wanted { track: original.map(str::to_owned), videos, ..Default::default() }
    }

    fn pick_audio(&mut self, playback: &PlaybackConfig) {
        if playback.force_original_audio {
            self.prefer_original_audio();
        }
        if playback.disable_drc_audio {
            // Only where the same track also exists without it.
            let plain = |f: &&Format| f.is_audio && !f.is_drc;
            let tracks: Vec<_> = self.offered().filter(plain).map(|f| f.track).collect();
            let dropped = self.drop_where(|f| f.is_audio && f.is_drc && tracks.contains(&f.track));
            if dropped > 0 {
                self.notes.push(format!("audio:no_drc({dropped})"));
            }
        }
    }

    fn prefer_original_audio(&mut self) {
        let audio = || self.formats.iter().filter(|f| f.is_audio);
        let first = audio().find_map(|f| f.track);
        let has_choice = audio().any(|f| f.track.is_some() && f.track != first);
        if !has_choice || !audio().any(|f| f.is_original) {
            return;
        }
        for f in self.formats.iter_mut().filter(|f| f.is_audio && (f.is_original || f.track.is_some())) {
            f.set_default = Some(f.is_original);
        }
        let dubs = self.drop_where(|f| f.is_audio && f.is_dub && !f.is_original);
        if dubs > 0 {
            self.notes.push(format!("audio:orig_only(dropped={dubs})"));
        }
    }

    /// Returns true when only audio is left, so the muxed formats must go too.
    fn pick_video(&mut self, playback: &PlaybackConfig, muxed: usize) -> bool {
        let codecs: [(bool, &str, FormatTest); 3] = [
            (playback.disable_av1, "no_av1", |f| f.is_av1),
            (playback.disable_vp9, "no_vp9", |f| f.is_vp9),
            (playback.disable_hdr, "no_hdr", |f| f.is_hdr),
        ];
        for (is_blocked, label, test) in codecs {
            // A video that only exists in the blocked format stays playable.
            if is_blocked && self.offered().any(|f| f.is_video && !test(f)) {
                self.drop_videos(&format!("{label}("), 0, test);
            }
        }
        if playback.music_audio_only && self.offered().any(|f| f.is_audio) {
            self.drop_videos("music_audio_only(dropped=", muxed, |_| true);
            return true;
        }
        let (min, max) = (playback.min_video_height, playback.max_video_height);
        if playback.radio_mode {
            if let Some(lowest) = self.heights().min() {
                self.drop_videos(&format!("radio_mode(keep<={lowest}p,dropped="), 0, |f| f.height > lowest);
            }
            return false;
        }
        if max > 0 {
            let limit = max.max(self.heights().min().unwrap_or(0));
            self.drop_videos(&format!("max_{max}p(dropped="), 0, |f| f.height > limit);
        }
        if min > 0 {
            let limit = min.min(self.heights().max().unwrap_or(0));
            self.drop_videos(&format!("min_{min}p(dropped="), 0, |f| f.height > 0 && f.height < limit);
        }
        false
    }

    fn heights(&self) -> impl Iterator<Item = u32> + '_ {
        self.offered().filter(|f| f.is_video && f.height > 0).map(|f| f.height)
    }
}
