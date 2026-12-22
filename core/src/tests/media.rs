use super::support::*;
use crate::integrations::{parse_sb_segments, Listen, SkipSegment};
use crate::media::testing::*;

/// A player that does what it is told, and notes it.
#[derive(Default)]
struct FakePlayer {
    seeks: Vec<i64>,
    pauses: usize,
    muted: bool,
    live_position: Option<i64>,
}

impl Players for FakePlayer {
    fn seek(&mut self, _: &str, to_ms: i64) -> bool {
        self.seeks.push(to_ms);
        true
    }

    fn pause(&mut self, _: &str) {
        self.pauses += 1;
    }

    fn is_muted(&mut self) -> bool {
        self.muted
    }

    fn live_position(&mut self, _: &str) -> Option<i64> {
        self.live_position
    }
}

/// One playing app, watched by the engine.
struct Session {
    engine: MediaEngine,
    player: FakePlayer,
}

impl Session {
    fn new(change: impl FnOnce(&mut Settings)) -> Self {
        let mut settings = Settings { enabled: true, apps: vec![YOUTUBE.into()], ..Settings::default() };
        change(&mut settings);
        let mut engine = MediaEngine::default();
        engine.configure(settings);
        Self { engine, player: FakePlayer::default() }
    }

    fn open(&mut self, video_id: &str, duration_ms: u64) {
        let (title, artist) = ("Bohemian Rhapsody".into(), "Queen".into());
        let is_live = duration_ms == 0;
        self.engine.set_track(Track { video_id: video_id.into(), title, artist, duration_ms, is_live });
    }

    /// The app reports a position, and the engine acts on it right away.
    fn at(&mut self, now: i64, position_ms: i64) -> Vec<EngineEvent> {
        let state = PlayerState {
            app: YOUTUBE.into(),
            playing: true,
            pausable: true,
            position_ms,
            updated_ms: now,
            speed: 1.0,
        };
        let now = Now { since_boot_ms: now, epoch_ms: 1_000_000 + now as u64 };
        self.engine.tick(&[state], now, &mut self.player).1
    }
}

fn segment(start_ms: u64, end_ms: u64, category: &str) -> SkipSegment {
    SkipSegment { start_ms, end_ms, category: category.into() }
}

#[test]
fn segments_are_skipped_once() {
    let mut session = Session::new(|on| on.skip_segments = true);
    session.open("vid1", 60_000);
    session.engine.set_segments("vid1".into(), vec![segment(10_000, 25_000, "sponsor")]);
    let events = session.at(1000, 12_000);
    assert_eq!(session.player.seeks, [25_000]);
    assert_eq!(events, [EngineEvent::Skipped { category: "sponsor".into(), saved_ms: 13_000 }]);
    // The app still reports the old position for a moment.
    assert!(session.at(2000, 12_000).is_empty());
    assert_eq!(session.player.seeks.len(), 1);
}

/// The app stops responding when it is sent to the very end, and never goes on to the next video.
#[test]
fn skipping_the_end_leaves_the_last_moment() {
    let mut session = Session::new(|on| on.skip_segments = true);
    session.open("vid1", 60_000);
    session.engine.set_segments("vid1".into(), vec![segment(50_000, 59_800, "outro")]);
    let events = session.at(1000, 52_000);
    assert_eq!(session.player.seeks, [59_400]);
    assert_eq!(events, [EngineEvent::Skipped { category: "outro".into(), saved_ms: 7_400 }]);
    assert!(session.at(8000, 59_500).is_empty(), "the rest is played");
}

/// The next video starts before its own segments have arrived.
#[test]
fn segments_never_apply_to_another_video() {
    let mut session = Session::new(|on| on.skip_segments = true);
    session.open("vid1", 60_000);
    session.engine.set_segments("vid1".into(), vec![segment(10_000, 25_000, "sponsor")]);
    session.open("vid2", 60_000);
    assert!(session.at(1000, 12_000).is_empty());
    assert!(session.player.seeks.is_empty());
    session.engine.set_segments("vid2".into(), vec![segment(11_000, 13_000, "intro")]);
    session.at(2000, 12_000);
    assert_eq!(session.player.seeks, [13_000]);
}

#[test]
fn highlight_is_jumped_to() {
    let found = br#"[{"segment":[42.5,42.5],"category":"poi_highlight"},
        {"segment":[10.0,12.0],"category":"sponsor"},{"segment":[60.0,75.0],"category":"sponsor"}]"#;
    let segments = parse_sb_segments(found, 5);
    let expected = [segment(42_500, 42_500, "poi_highlight"), segment(60_000, 75_000, "sponsor")];
    assert_eq!(segments, expected, "shorter than 5 seconds is not worth a jump");

    let mut session = Session::new(|on| on.jump_to_highlight = true);
    session.open("vid1", 120_000);
    session.engine.set_segments("vid1".into(), segments);
    let events = session.at(1000, 1500);
    assert_eq!(session.player.seeks, [42_500]);
    assert!(matches!(&events[..], [EngineEvent::Skipped { category, .. }] if category == "poi_highlight"));
}

#[test]
fn loop_repeats_as_often_as_wanted() {
    let mut session = Session::new(|on| on.loop_limit = 1);
    session.open("vid1", 300_000);
    session.engine.set_loop(LoopMode::Video);
    assert!(session.at(1000, 150_000).is_empty());
    assert!(session.at(150_000, 299_600).is_empty());
    assert_eq!(session.player.seeks, [0]);
    assert_eq!(session.at(500_000, 299_600), [EngineEvent::LoopFinished]);
    assert_eq!(session.player.seeks, [0]);
}

#[test]
fn part_of_a_video_is_repeated() {
    let mut session = Session::new(|_| {});
    session.open("vid1", 300_000);
    session.engine.set_loop(LoopMode::Between { a_ms: 20_000, b_ms: 40_000 });
    session.at(1000, 39_000);
    assert!(session.player.seeks.is_empty());
    session.at(3000, 40_100);
    assert_eq!(session.player.seeks, [20_000]);
}

#[test]
fn sleep_timer_pauses_once() {
    let mut session = Session::new(|_| {});
    session.open("vid1", 60_000);
    session.engine.set_sleep(1_006_000);
    assert!(session.at(5000, 5000).is_empty());
    assert_eq!(session.at(6000, 6000), [EngineEvent::SleepTriggered]);
    assert!(session.at(7000, 7000).is_empty());
    assert_eq!(session.player.pauses, 1);
}

#[test]
fn muting_pauses_but_play_still_works() {
    let mut session = Session::new(|on| on.pause_when_muted = true);
    session.open("vid1", 60_000);
    session.at(1000, 1000);
    assert_eq!(session.player.pauses, 0);
    session.player.muted = true;
    session.at(5000, 5000);
    session.at(9000, 9000);
    assert_eq!(session.player.pauses, 1);

    assert!(parse_media_volume_is_zero("volume is 0 in range [0..15]"));
    assert!(!parse_media_volume_is_zero("volume is 8 in range [0..15]"));
}

#[test]
fn half_a_song_counts_as_a_listen() {
    let mut session = Session::new(|on| on.report_listens = true);
    session.open("vid1", 300_000);
    assert!(session.at(1000, 149_000).is_empty());
    let listen = Listen { artist: "Queen".into(), title: "Bohemian Rhapsody".into(), duration_ms: 300_000 };
    assert_eq!(session.at(3000, 151_000), [EngineEvent::Listened(listen)]);
    assert!(session.at(5000, 153_000).is_empty(), "only once");
}

/// YouTube opens a stream at its latest moment, and Android reports 0 for anything without an end.
#[test]
fn live_stream_continues_where_it_was_left() {
    let mut session = Session::new(|on| on.remember_live_position = true);
    let mut at = |opens: Option<&str>, now, position| {
        if let Some(id) = opens {
            session.open(id, 0);
        }
        session.player.live_position = Some(position);
        session.at(now, 0);
        session.player.seeks.clone()
    };
    assert!(at(Some("live1"), 1000, 7_200_000).is_empty());
    assert!(at(None, 9000, 7_208_000).is_empty(), "nothing to go back to yet");
    assert_eq!(at(Some("live1"), 60_000, 7_259_000), [7_208_000]);
    assert_eq!(at(None, 70_000, 7_218_000).len(), 1);
    assert_eq!(at(None, 80_000, 7_279_000).len(), 1, "the viewer went to the latest moment");
    assert!(at(Some("live2"), 90_000, 5000).len() == 1);
    assert_eq!(at(Some("live1"), 100_000, 15_000).len(), 1, "the player still reports the previous stream");
    assert_eq!(at(None, 102_000, 7_301_000), [7_208_000, 7_279_000]);

    let dump = "package=com.other\n state=PlaybackState {state=PLAYING(3), position=7, buffered position=0}\n\
        package=com.google.android.youtube\n active=true\n \
        state=PlaybackState {state=PLAYING(3), position=12620281569, buffered position=0, speed=1.0}\n";
    assert_eq!(parse_dumped_position(dump, YOUTUBE), Some(12_620_281_569));
    assert_eq!(parse_dumped_position(dump, "com.google.android"), None);
}

/// Without this, the engine would hold a connection to the media service all day.
#[test]
fn engine_rests_unless_an_option_needs_it() {
    let needs = |change: fn(&mut Settings)| Session::new(change).engine.is_needed();
    assert!(!needs(|_| {}));
    assert!(needs(|on| on.skip_segments = true));
    assert!(needs(|on| on.pause_when_muted = true));
    assert!(!needs(|on| (on.enabled, on.skip_segments) = (false, true)), "paused");

    let mut session = Session::new(|on| on.skip_segments = true);
    assert!(!session.engine.has_work(), "no segments yet");
    session.engine.set_segments(String::new(), vec![segment(0, 5000, "sponsor")]);
    assert!(session.engine.has_work());
    let mut session = Session::new(|_| {});
    session.engine.set_sleep(1);
    assert!(session.engine.is_needed() && session.engine.has_work());
}

/// Values in the order in which Android writes them.
struct FakeParcel(std::vec::IntoIter<Value>);

enum Value {
    Int(i32),
    Long(i64),
    Float(f32),
}

impl ParcelRead for FakeParcel {
    type Remote = i32;

    fn read_i32(&mut self) -> Result<i32, i32> {
        let Some(Value::Int(value)) = self.0.next() else { return Err(-1) };
        Ok(value)
    }

    fn read_i64(&mut self) -> Result<i64, i32> {
        let Some(Value::Long(value)) = self.0.next() else { return Err(-1) };
        Ok(value)
    }

    fn read_f32(&mut self) -> Result<f32, i32> {
        let Some(Value::Float(value)) = self.0.next() else { return Err(-1) };
        Ok(value)
    }

    fn read_remote(&mut self) -> Result<Option<i32>, i32> {
        self.read_i32().map(|id| (id > 0).then_some(id))
    }
}

#[test]
fn media_sessions_are_read_from_binder() {
    use Value::{Float, Int, Long};
    let parcel = |values: Vec<Value>| FakeParcel(values.into_iter());
    // Two tokens, of which the first is null.
    let tokens = decode_session_token_list(&mut parcel(vec![Int(2), Int(0), Int(1), Int(12_022), Int(99)])).unwrap();
    assert_eq!(tokens.iter().map(|token| (token.uid, token.controller)).collect::<Vec<_>>(), [(12_022, 99)]);
    assert!(decode_session_token_list(&mut parcel(vec![Int(2), Int(1)])).is_err());

    let playing = vec![Int(1), Int(3), Long(45_000), Float(1.5), Long(100_000)];
    let state = decode_playback_state(&mut parcel(playing)).unwrap().unwrap();
    assert_eq!((state.position_ms, state.speed, state.updated_ms), (45_000, 1.5, 100_000));
    assert!(state.is_playing() && state.is_pausable());
    assert_eq!(decode_playback_state(&mut parcel(vec![Int(0)])), Ok(None));
}

/// Writes a DEX file with the two media interfaces, where every method has an unusual number.
fn write_dex() -> Vec<u8> {
    const NAME: &str = "Ljava/lang/String;";
    let (manager, controller) = ("Landroid/media/session/ISessionManager", "Landroid/media/session/ISessionController");
    let stubs = [
        (format!("{manager}$Stub;"), vec![("getSessions", 7)]),
        (
            format!("{controller}$Stub;"),
            vec![("getPackageName", 6), ("getPlaybackState", 36), ("pause", 24), ("seekTo", 200)],
        ),
    ];
    let methods = [
        (manager, "getSessions", vec!["Landroid/content/ComponentName;", "I"]),
        (controller, "getPackageName", vec![]),
        (controller, "getPlaybackState", vec![]),
        (controller, "pause", vec![NAME, NAME]),
        (controller, "seekTo", vec![NAME, "J"]),
    ];

    let mut strings: Vec<String> = [NAME, "I", "J", "Landroid/content/ComponentName;"].map(String::from).to_vec();
    strings.extend([manager, controller].map(|name| format!("{name};")));
    strings.extend(stubs.iter().map(|(class, _)| class.clone()));
    let type_count = strings.len();
    strings.extend(methods.iter().map(|(_, name, _)| name.to_string()));
    strings.push("DESCRIPTOR".into());
    strings.extend(methods.iter().map(|(_, name, _)| format!("TRANSACTION_{name}")));
    let id = |text: &str| strings.iter().position(|known| known == text).unwrap() as u32;

    // The tables come first and have a known size, so what they point to can be written after them.
    let field_count = 2 + methods.len();
    let counts = [strings.len(), type_count, methods.len(), field_count, methods.len(), stubs.len()];
    let sizes = [4, 4, 12, 8, 8, 32];
    let data_start = 112 + counts.iter().zip(sizes).map(|(count, size)| count * size).sum::<usize>();
    let mut data = Vec::new();
    let mut add = |bytes: &[u8]| {
        data.extend_from_slice(bytes);
        (data_start + data.len() - bytes.len()) as u32
    };
    let mut tables: [Vec<u8>; 6] = Default::default();
    let [string_table, type_table, prototype_table, field_table, method_table, class_table] = &mut tables;
    for text in &strings {
        string_table.extend(add(&[&[text.len() as u8], text.as_bytes(), &[0]].concat()).to_le_bytes());
    }
    (0..type_count as u32).for_each(|index| type_table.extend(index.to_le_bytes()));
    for (index, (class, name, parameters)) in methods.iter().enumerate() {
        let list: Vec<u8> = parameters.iter().flat_map(|name| (id(name) as u16).to_le_bytes()).collect();
        let list = [&(parameters.len() as u32).to_le_bytes()[..], &list].concat();
        let list = if parameters.is_empty() { 0 } else { add(&list) };
        prototype_table.extend([0, 0, list].map(u32::to_le_bytes).concat());
        method_table.extend([id(&format!("{class};")) as u16, index as u16].map(u16::to_le_bytes).concat());
        method_table.extend(id(name).to_le_bytes());
    }
    for (class, codes) in &stubs {
        let count = codes.len() as u8 + 1;
        let first_field = (field_table.len() / 8) as u8;
        // Every class starts with a constant that is no number.
        let (mut fields, mut values) = (vec![count, 0, 0, 0, first_field, 0x19], vec![count, 0x17, 0]);
        let mut add_field = |name: &str| field_table.extend([0, id(name)].map(u32::to_le_bytes).concat());
        add_field("DESCRIPTOR");
        for (method, code) in codes {
            add_field(&format!("TRANSACTION_{method}"));
            fields.extend([1, 0x19]);
            values.extend(if *code < 0x80 { vec![0x04, *code] } else { vec![0x24, *code, 0] });
        }
        class_table.extend([id(class), 0, 0, 0, 0, 0, add(&fields), add(&values)].map(u32::to_le_bytes).concat());
    }

    let size = (data_start + data.len()) as u32;
    let mut dex = b"dex\n039\0".to_vec();
    dex.resize(56, 0);
    dex[32..36].copy_from_slice(&size.to_le_bytes());
    let mut start = 112;
    for (count, size) in counts.iter().zip(sizes) {
        dex.extend([*count as u32, start].map(u32::to_le_bytes).concat());
        start += (count * size) as u32;
    }
    dex.resize(112, 0);
    [dex, tables.concat(), data].concat()
}

fn write_zip(name: &str, content: &[u8]) -> Vec<u8> {
    let packed = crate::compression::deflate_raw(content).unwrap();
    let short =
        |numbers: &[usize]| numbers.iter().flat_map(|&number| (number as u16).to_le_bytes()).collect::<Vec<_>>();
    let long = |numbers: &[usize]| numbers.iter().flat_map(|&number| (number as u32).to_le_bytes()).collect::<Vec<_>>();
    let sizes = long(&[0, packed.len(), content.len()]);
    let file =
        [b"PK\x03\x04", &short(&[20, 0, 8, 0, 0])[..], &sizes, &short(&[name.len(), 0]), name.as_bytes(), &packed];
    let mut zip = file.concat();
    let index = zip.len();
    let entry =
        [b"PK\x01\x02", &short(&[20, 20, 0, 8, 0, 0])[..], &sizes, &short(&[name.len(), 0, 0, 0, 0, 0, 0, 0, 0])];
    zip.extend(entry.concat());
    zip.extend(name.as_bytes());
    let size = zip.len() - index;
    zip.extend([b"PK\x05\x06", &short(&[0, 0, 1, 1])[..], &long(&[size, index]), &short(&[0])].concat());
    zip
}

#[test]
fn media_methods_are_found_in_the_framework() {
    let dex = write_dex();
    let vdex = [b"vdex027\0some header", &dex[..], b"the rest"].concat();
    for file in [write_zip("classes2.dex", &dex), vdex] {
        let mut abi = PartialAbi::default();
        assert!(abi.scan(&file) && abi.is_complete());
        let abi = abi.finalize(36);
        let methods = [abi.get_sessions, abi.get_package_name, abi.get_playback_state, abi.pause, abi.seek_to];
        assert_eq!(methods.map(|method| (method.tx_code, method.argc)), [(7, 2), (6, 0), (36, 0), (24, 2), (200, 2)]);
        assert!(abi.get_sessions.takes_int);
    }
    assert!(!PartialAbi::default().scan(&write_zip("classes.txt", &dex)));
    assert_eq!(PartialAbi::default().finalize(33), fallback_abi(33));
}

#[test]
fn damaged_framework_files_are_no_problem() {
    let dex = write_dex();
    let zip = write_zip("classes.dex", &dex);
    for file in [&dex, &zip] {
        for end in 0..file.len() {
            PartialAbi::default().scan(&file[..end]);
        }
    }
    let mut random = Random(7);
    for _ in 0..20_000 {
        let mut dex = dex.clone();
        for _ in 0..4 {
            let at = random.below(dex.len());
            dex[at] = [0, 1, 0x7f, 0x80, 0xff][random.below(5)];
        }
        PartialAbi::default().scan(&dex);
    }
}
