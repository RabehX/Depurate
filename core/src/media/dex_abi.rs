//! Finds out how this phone's media service is called.
//!
//! The service has no fixed interface: the number of each method, and what it takes, differ between Android
//! versions and vendors. Both are written in the framework's own code, so they are read from there.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;

use memchr::memmem;
use serde::Serialize;

use crate::compression::inflate_raw;

const MANAGER: &str = "Landroid/media/session/ISessionManager";
const CONTROLLER: &str = "Landroid/media/session/ISessionController";
const MAX_DEX_SIZE: usize = 32 * 1024 * 1024;

const FRAMEWORK_FILES: &[&str] = &[
    "/system/framework/framework.jar",
    "/system/framework/framework-minus-apex.jar",
    "/apex/com.android.media/javalib/updatable-media.jar",
    "/system/framework/updatable-media.jar",
    "/system/framework/arm64/boot-framework.vdex",
    "/system/framework/arm/boot-framework.vdex",
    "/system/framework/x86_64/boot-framework.vdex",
    "/system/framework/boot-framework.vdex",
    "/apex/com.android.media/javalib/arm64/updatable-media.vdex",
    "/apex/com.android.media/javalib/arm/updatable-media.vdex",
    "/apex/com.android.media/javalib/x86_64/updatable-media.vdex",
];

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct MethodSig {
    pub tx_code: u32,
    pub argc: u8,
    /// Its last parameter is an `int`.
    pub takes_int: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct MediaBinderAbi {
    pub source: String,
    pub get_sessions: MethodSig,
    pub get_package_name: MethodSig,
    pub get_playback_state: MethodSig,
    pub seek_to: MethodSig,
    pub pause: MethodSig,
}

/// What a method takes. Vendors add methods with the same name, so there can be several.
#[derive(Debug, Clone, Copy)]
struct Shape {
    argc: u8,
    starts_with_text: bool,
    /// The type of the last parameter as DEX writes it: `I` for int, `J` for long.
    last: &'static str,
}

/// What was found out about one of the two interfaces, by method name.
#[derive(Debug, Default)]
struct Interface {
    codes: HashMap<String, u32>,
    shapes: HashMap<String, Vec<Shape>>,
}

#[derive(Debug, Default)]
pub struct PartialAbi {
    sources: Vec<&'static str>,
    manager: Interface,
    controller: Interface,
}

/// Reads the framework's files until everything is known. Whatever is not found gets its usual value.
pub fn resolve_media_binder_abi(api_level: u32) -> MediaBinderAbi {
    let mut abi = PartialAbi::default();
    for path in FRAMEWORK_FILES {
        if abi.is_complete() {
            break;
        }
        if fs::read(path).is_ok_and(|file| abi.scan(&file)) {
            abi.sources.push(path);
        }
    }
    abi.finalize(api_level)
}

/// What Android 12 to 17 use when the vendor changed nothing.
pub fn fallback_abi(api_level: u32) -> MediaBinderAbi {
    let method = |tx_code, argc, takes_int| MethodSig { tx_code, argc, takes_int };
    MediaBinderAbi {
        source: format!("fallback:api{api_level}"),
        get_sessions: method(2, 2, true),
        get_package_name: method(5, 0, false),
        pause: method(22, 1, false),
        seek_to: method(28, 2, false),
        get_playback_state: method(33, 0, false),
    }
}

impl Interface {
    /// Describes a method. Of several with this name, the first that passes the earliest test is used.
    fn method(&self, name: &str, usual: MethodSig, tests: &[fn(&Shape) -> bool]) -> MethodSig {
        let shapes = self.shapes.get(name).map_or(&[][..], Vec::as_slice);
        let shape = tests.iter().find_map(|test| shapes.iter().find(|shape| test(shape)));
        MethodSig {
            tx_code: self.codes.get(name).copied().unwrap_or(usual.tx_code),
            argc: shape.map_or(usual.argc, |shape| shape.argc),
            takes_int: shape.map_or(usual.takes_int, |shape| shape.last == "I"),
        }
    }
}

impl PartialAbi {
    pub fn is_complete(&self) -> bool {
        let has = |interface: &Interface, name| interface.codes.contains_key(name);
        (has(&self.manager, "getSessions") || has(&self.manager, "getSessionsForUser"))
            && ["getPackageName", "getPlaybackState", "seekTo", "pause"].iter().all(|name| has(&self.controller, name))
    }

    pub fn finalize(self, api_level: u32) -> MediaBinderAbi {
        let usual = fallback_abi(api_level);
        let (manager, controller) = (&self.manager, &self.controller);
        let get_sessions = if manager.codes.contains_key("getSessions") { "getSessions" } else { "getSessionsForUser" };
        let getter: &[fn(&Shape) -> bool] = &[|shape| shape.argc == 0, |_| true];
        let takes_position = |shape: &Shape| shape.last == "J";
        MediaBinderAbi {
            source: if self.sources.is_empty() { usual.source } else { self.sources.join("+") },
            get_sessions: manager.method(
                get_sessions,
                usual.get_sessions,
                &[|shape| shape.argc == 2 && shape.last == "I", |shape| shape.argc <= 2],
            ),
            get_package_name: controller.method("getPackageName", usual.get_package_name, getter),
            get_playback_state: controller.method("getPlaybackState", usual.get_playback_state, getter),
            seek_to: controller.method(
                "seekTo",
                usual.seek_to,
                &[|shape| shape.argc == 2 && shape.last == "J", takes_position],
            ),
            pause: controller.method(
                "pause",
                usual.pause,
                &[|shape| shape.argc == 1 && shape.starts_with_text, |shape| shape.starts_with_text, |_| true],
            ),
        }
    }

    /// Looks through a `.jar` or `.vdex` file. Returns whether it holds anything about the interfaces.
    pub fn scan(&mut self, file: &[u8]) -> bool {
        let mut found = false;
        if file.starts_with(b"PK") {
            for entry in zip_entries(file).unwrap_or_default() {
                found |= !self.is_complete() && entry.unpack().is_some_and(|dex| self.scan_dex(&dex));
            }
        } else {
            for dex in embedded_dex_files(file) {
                found |= !self.is_complete() && self.scan_dex(dex);
            }
        }
        found
    }

    fn scan_dex(&mut self, bytes: &[u8]) -> bool {
        if memmem::find(bytes, MANAGER.as_bytes()).or(memmem::find(bytes, CONTROLLER.as_bytes())).is_none() {
            return false;
        }
        let Some(dex) = Dex::new(bytes) else { return false };
        let mut found = false;
        for (interface, name) in [(&mut self.manager, MANAGER), (&mut self.controller, CONTROLLER)] {
            for class in dex.classes().filter(|class| dex.class_name(class) == Some(&format!("{name}$Stub;"))) {
                for (method, code) in dex.transaction_codes(class).unwrap_or_default() {
                    interface.codes.insert(method.to_owned(), code);
                    found = true;
                }
            }
            for (method, shape) in dex.methods_of(&format!("{name};")) {
                interface.shapes.entry(method.to_owned()).or_default().push(shape);
                found = true;
            }
        }
        found
    }
}

struct ZipEntry<'a> {
    is_packed: bool,
    content: &'a [u8],
}

impl<'a> ZipEntry<'a> {
    fn unpack(&self) -> Option<Cow<'a, [u8]>> {
        if self.is_packed {
            inflate_raw(self.content, MAX_DEX_SIZE).ok().map(Cow::Owned)
        } else {
            Some(Cow::Borrowed(self.content))
        }
    }
}

/// The `.dex` files in a zip archive.
fn zip_entries(zip: &[u8]) -> Option<Vec<ZipEntry<'_>>> {
    let end = memmem::rfind(zip, b"PK\x05\x06")?;
    let mut at = u32_at(zip, end + 16)? as usize;
    let mut entries = Vec::new();
    for _ in 0..u16_at(zip, end + 10)? {
        let entry = zip.get(at..)?;
        if !entry.starts_with(b"PK\x01\x02") {
            break;
        }
        let length = |field| u16_at(entry, field).map(usize::from);
        let name = entry.get(46..46 + length(28)?)?;
        at += 46 + name.len() + length(30)? + length(32)?;
        if name.ends_with(b".dex") {
            let file = zip.get(u32_at(entry, 42)? as usize..)?;
            let start = 30 + usize::from(u16_at(file, 26)?) + usize::from(u16_at(file, 28)?);
            let content = file.get(start..start.checked_add(u32_at(entry, 20)? as usize)?)?;
            entries.push(ZipEntry { is_packed: length(10)? != 0, content });
        }
    }
    Some(entries)
}

/// The DEX files inside a `.vdex` file.
fn embedded_dex_files(vdex: &[u8]) -> Vec<&[u8]> {
    let (mut at, mut files) = (0, Vec::new());
    while let Some(offset) = memmem::find(&vdex[at..], DEX_MAGIC) {
        at += offset;
        let size = u32_at(vdex, at + 32).unwrap_or(0) as usize;
        match vdex[at..].get(..size) {
            Some(dex) if size > DEX_MAGIC.len() => {
                files.push(dex);
                at += size;
            }
            _ => at += DEX_MAGIC.len(),
        }
    }
    files
}

const DEX_MAGIC: &[u8] = b"dex\n0";

/// A table of the DEX format: how many entries it has, and where it starts.
type Table = (usize, usize);

/// Android's code format: https://source.android.com/docs/core/runtime/dex-format
struct Dex<'a> {
    bytes: &'a [u8],
    strings: Table,
    types: Table,
    prototypes: Table,
    fields: Table,
    methods: Table,
    classes: Table,
}

impl<'a> Dex<'a> {
    fn new(bytes: &'a [u8]) -> Option<Self> {
        let table = |at| Some((u32_at(bytes, at)? as usize, u32_at(bytes, at + 4)? as usize));
        bytes.starts_with(DEX_MAGIC).then_some(())?;
        Some(Self {
            bytes,
            strings: table(56)?,
            types: table(64)?,
            prototypes: table(72)?,
            fields: table(80)?,
            methods: table(88)?,
            classes: table(96)?,
        })
    }

    fn entry(&self, (count, start): Table, index: usize, size: usize) -> Option<&'a [u8]> {
        let at = start.checked_add(index.checked_mul(size)?)?;
        self.bytes.get(at..)?.get(..size).filter(|_| index < count)
    }

    fn entries(&self, table: Table, size: usize) -> impl Iterator<Item = &'a [u8]> + '_ {
        (0..table.0).map_while(move |index| self.entry(table, index, size))
    }

    fn string(&self, index: usize) -> Option<&'a str> {
        let mut text = self.bytes.get(u32_at(self.entry(self.strings, index, 4)?, 0)? as usize..)?;
        read_uleb128(&mut text)?; // its length in UTF-16
        std::str::from_utf8(&text[..memchr::memchr(0, text)?]).ok()
    }

    fn type_name(&self, index: usize) -> Option<&'a str> {
        self.string(u32_at(self.entry(self.types, index, 4)?, 0)? as usize)
    }

    fn classes(&self) -> impl Iterator<Item = &'a [u8]> + '_ {
        self.entries(self.classes, 32)
    }

    fn class_name(&self, class: &[u8]) -> Option<&'a str> {
        self.type_name(u32_at(class, 0)? as usize)
    }

    /// The numbers of the methods, which the class keeps in constants like `TRANSACTION_pause`.
    fn transaction_codes(&self, class: &[u8]) -> Option<Vec<(&'a str, u32)>> {
        let part = |at| self.bytes.get(u32_at(class, at)? as usize..);
        let (mut fields, mut values) = (part(24)?, part(28)?);
        let field_count = read_uleb128(&mut fields)?;
        for _other_member_counts in 0..3 {
            read_uleb128(&mut fields)?;
        }
        let value_count = read_uleb128(&mut values)?;
        let (mut index, mut codes) = (0usize, Vec::new());
        for _ in 0..field_count.min(value_count) {
            // Each index is stored as the distance from the one before.
            index = index.checked_add(read_uleb128(&mut fields)? as usize)?;
            read_uleb128(&mut fields)?; // access flags
            let value = read_constant(&mut values, 0)?;
            let name = self.string(u32_at(self.entry(self.fields, index, 8)?, 4)? as usize);
            if let (Some(method), Some(code)) = (name.and_then(|name| name.strip_prefix("TRANSACTION_")), value) {
                codes.push((method, code));
            }
        }
        Some(codes)
    }

    fn methods_of(&self, class: &str) -> Vec<(&'a str, Shape)> {
        let names = self.entries(self.types, 4).map(|name| self.string(u32_at(name, 0)? as usize));
        let class = names.enumerate().find(|(_, name)| *name == Some(class)).map(|(index, _)| index);
        let methods = self.entries(self.methods, 8);
        let of_class = methods.filter(|method| class.is_some() && u16_at(method, 0).map(usize::from) == class);
        let describe = |method: &[u8]| {
            let name = self.string(u32_at(method, 4)? as usize)?;
            Some((name, self.shape(usize::from(u16_at(method, 2)?))?))
        };
        of_class.filter_map(describe).collect()
    }

    fn shape(&self, prototype: usize) -> Option<Shape> {
        let list = u32_at(self.entry(self.prototypes, prototype, 12)?, 8)? as usize;
        if list == 0 {
            return Some(Shape { argc: 0, starts_with_text: false, last: "" });
        }
        let list = self.bytes.get(list..)?;
        let argc = u8::try_from(u32_at(list, 0)?).ok()?;
        let parameter = |index: u8| self.type_name(usize::from(u16_at(list, 4 + 2 * usize::from(index))?));
        let last = match parameter(argc.checked_sub(1)?)? {
            "I" => "I",
            "J" => "J",
            _ => "",
        };
        Some(Shape { argc, starts_with_text: parameter(0)? == "Ljava/lang/String;", last })
    }
}

/// Steps over one constant. Returns its value when it is a positive `int`.
fn read_constant(from: &mut &[u8], depth: u8) -> Option<Option<u32>> {
    const INT: u8 = 0x04;
    const ARRAY: u8 = 0x1c;
    const ANNOTATION: u8 = 0x1d;
    const NULL: u8 = 0x1e;
    const BOOLEAN: u8 = 0x1f;
    let &header = from.split_off_first()?;
    match header & 0x1f {
        NULL | BOOLEAN => {}
        kind @ (ARRAY | ANNOTATION) if depth < 8 => {
            if kind == ANNOTATION {
                read_uleb128(from)?; // its type
            }
            for _ in 0..read_uleb128(from)? {
                if kind == ANNOTATION {
                    read_uleb128(from)?; // the name of a value
                }
                read_constant(from, depth + 1)?;
            }
        }
        ARRAY | ANNOTATION => return None,
        kind => {
            let bytes = from.split_off(..usize::from(header >> 5) + 1)?;
            let is_positive = bytes.last().is_some_and(|&highest| highest < 0x80);
            if kind == INT && is_positive {
                return Some(Some(bytes.iter().rev().fold(0, |value, &byte| value << 8 | u32::from(byte))));
            }
        }
    }
    Some(None)
}

fn read_uleb128(from: &mut &[u8]) -> Option<u32> {
    let mut value = 0;
    for shift in [0, 7, 14, 21, 28] {
        let &byte = from.split_off_first()?;
        value |= u32::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    bytes.get(at..)?.first_chunk().copied().map(u16::from_le_bytes)
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..)?.first_chunk().copied().map(u32::from_le_bytes)
}
