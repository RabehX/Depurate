// SPDX-License-Identifier: GPL-3.0-or-later
//! Schema-less Protobuf reading and editing.
//!
//! Everything borrows from the original buffer. `edit_fields` allocates only once something
//! actually changes, and copies untouched bytes verbatim.

use std::borrow::Cow;
use std::ops::Range;

use memchr::memmem;

type WireResult<T> = Result<T, &'static str>;

const MAX_FIELD_NUMBER: u64 = (1 << 29) - 1;
const CUT_OFF: &str = "the message is cut off";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireValue<'a> {
    Varint(u64),
    Fixed64([u8; 8]),
    Bytes(Cow<'a, [u8]>),
    Fixed32([u8; 4]),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field<'a> {
    pub number: u32,
    pub value: WireValue<'a>,
}

impl<'a> Field<'a> {
    pub fn varint(number: u32, v: u64) -> Self {
        Self { number, value: WireValue::Varint(v) }
    }

    pub fn bytes(number: u32, v: Vec<u8>) -> Self {
        Self { number, value: WireValue::Bytes(Cow::Owned(v)) }
    }

    pub fn borrowed(number: u32, v: &'a [u8]) -> Self {
        Self { number, value: WireValue::Bytes(Cow::Borrowed(v)) }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        match &self.value {
            WireValue::Bytes(b) => Some(b),
            _ => None,
        }
    }

    /// The payload with the lifetime of the decoded buffer rather than of this field.
    pub fn as_borrowed_bytes(&self) -> Option<&'a [u8]> {
        match self.value {
            WireValue::Bytes(Cow::Borrowed(b)) => Some(b),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&'a str> {
        std::str::from_utf8(self.as_borrowed_bytes()?).ok()
    }

    pub fn as_varint(&self) -> Option<u64> {
        match self.value {
            WireValue::Varint(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_f32(&self) -> Option<f32> {
        match self.value {
            WireValue::Fixed32(b) => Some(f32::from_le_bytes(b)),
            _ => None,
        }
    }
}

/// Reads the fields of one message in order. Yields one error and stops if the wire format breaks.
struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn varint(&mut self) -> WireResult<u64> {
        let mut value = 0u64;
        for shift in (0..70).step_by(7) {
            let byte = *self.buf.get(self.pos).ok_or(CUT_OFF)?;
            self.pos += 1;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err("varint overflow")
    }

    fn take(&mut self, len: usize) -> WireResult<&'a [u8]> {
        let end = self.pos.checked_add(len).ok_or("length overflow")?;
        let bytes = self.buf.get(self.pos..end).ok_or(CUT_OFF)?;
        self.pos = end;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> WireResult<[u8; N]> {
        self.take(N)?.try_into().map_err(|_| CUT_OFF)
    }

    fn field(&mut self) -> WireResult<Field<'a>> {
        let tag = self.varint()?;
        let number = tag >> 3;
        if number == 0 || number > MAX_FIELD_NUMBER {
            return Err("invalid field number");
        }
        let value = match tag & 7 {
            0 => WireValue::Varint(self.varint()?),
            1 => WireValue::Fixed64(self.array()?),
            2 => {
                let len = usize::try_from(self.varint()?).map_err(|_| "length overflow")?;
                WireValue::Bytes(Cow::Borrowed(self.take(len)?))
            }
            5 => WireValue::Fixed32(self.array()?),
            _ => return Err("unsupported wire type"),
        };
        Ok(Field { number: number as u32, value })
    }
}

impl<'a> Iterator for Reader<'a> {
    type Item = WireResult<Field<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.pos >= self.buf.len() {
            return None;
        }
        let field = self.field();
        if field.is_err() {
            self.pos = self.buf.len();
        }
        Some(field)
    }
}

/// The fields of `buf`, or none at all when any is malformed: text whose first bytes happen to
/// look like a field must not be read as a message.
pub fn fields(buf: &[u8]) -> impl Iterator<Item = Field<'_>> {
    let buf = if validate(buf).is_ok() { buf } else { &[] };
    Reader { buf, pos: 0 }.map_while(Result::ok)
}

/// The size of the first field in `buf`, or `None` while its end is still missing.
pub fn first_field_size(buf: &[u8]) -> WireResult<Option<usize>> {
    let mut reader = Reader { buf, pos: 0 };
    match reader.field() {
        Ok(_) => Ok(Some(reader.pos)),
        Err(CUT_OFF) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Checks the wire format of the top level of `buf`.
pub fn validate(buf: &[u8]) -> WireResult<()> {
    Reader { buf, pos: 0 }.try_for_each(|f| f.map(drop))
}

pub fn decode_fields(buf: &[u8]) -> WireResult<Vec<Field<'_>>> {
    Reader { buf, pos: 0 }.collect()
}

/// The first field `num`, when it holds bytes.
pub fn find_bytes(buf: &[u8], num: u32) -> Option<&[u8]> {
    fields(buf).find(|f| f.number == num)?.as_borrowed_bytes()
}

/// Follows the first match at every step of `path`.
pub fn find_path<'a>(buf: &'a [u8], path: &[u32]) -> Option<&'a [u8]> {
    path.iter().try_fold(buf, |b, &num| find_bytes(b, num))
}

/// Tries `pick` on every message reachable through `path` and returns the first hit.
pub fn find_map_at<'a, T>(buf: &'a [u8], path: &[u32], pick: &dyn Fn(&'a [u8]) -> Option<T>) -> Option<T> {
    let Some((&num, rest)) = path.split_first() else { return pick(buf) };
    fields(buf).filter(|f| f.number == num).find_map(|f| find_map_at(f.as_borrowed_bytes()?, rest, pick))
}

pub fn has_any_field_id(buf: &[u8], ids: &[u32]) -> bool {
    fields(buf).any(|f| ids.contains(&f.number))
}

pub fn has_extension(buf: &[u8], id: u32) -> bool {
    has_any_field_id(buf, &[id])
}

pub fn encode_varint_into(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// Wire tag of a length-delimited field, for spotting an extension anywhere in raw bytes.
pub fn bytes_tag(number: u32) -> Vec<u8> {
    let mut tag = Vec::with_capacity(5);
    encode_varint_into(u64::from(number) << 3 | 2, &mut tag);
    tag
}

fn encode_field_into(field: &Field<'_>, out: &mut Vec<u8>) {
    let tag = u64::from(field.number) << 3;
    match &field.value {
        WireValue::Varint(v) => {
            encode_varint_into(tag, out);
            encode_varint_into(*v, out);
        }
        WireValue::Fixed64(b) => {
            encode_varint_into(tag | 1, out);
            out.extend_from_slice(b);
        }
        WireValue::Bytes(b) => {
            encode_varint_into(tag | 2, out);
            encode_varint_into(b.len() as u64, out);
            out.extend_from_slice(b);
        }
        WireValue::Fixed32(b) => {
            encode_varint_into(tag | 5, out);
            out.extend_from_slice(b);
        }
    }
}

fn max_encoded_len(field: &Field) -> usize {
    15 + field.as_bytes().map_or(0, <[u8]>::len)
}

pub fn encode_fields(fields: &[Field<'_>]) -> Vec<u8> {
    let mut out = Vec::with_capacity(fields.iter().map(max_encoded_len).sum());
    fields.iter().for_each(|f| encode_field_into(f, &mut out));
    out
}

/// What to do with one field while editing a message.
pub enum Edit {
    Keep,
    Drop,
    Replace(Vec<u8>),
    /// Look inside. Only `walk_bytes` recurses; `edit_fields` keeps the field.
    Descend,
}

impl From<Option<Vec<u8>>> for Edit {
    fn from(edited: Option<Vec<u8>>) -> Self {
        edited.map_or(Self::Keep, Self::Replace)
    }
}

/// Runs `edit` on every bytes field of one message. Returns `None` when nothing changed or the
/// message is malformed, so callers can keep using the original buffer.
pub fn edit_fields<'a>(buf: &'a [u8], mut edit: impl FnMut(u32, &'a [u8]) -> Edit) -> Option<Vec<u8>> {
    validate(buf).ok()?;
    let mut reader = Reader { buf, pos: 0 };
    let mut edits = Vec::new();
    loop {
        let start = reader.pos;
        let Some(Ok(field)) = reader.next() else { break };
        let Some(val) = field.as_borrowed_bytes() else { continue };
        let new = match edit(field.number, val) {
            Edit::Keep | Edit::Descend => continue,
            Edit::Drop => None,
            Edit::Replace(new) => Some(Field::bytes(field.number, new)),
        };
        edits.push((start..reader.pos, new));
    }
    (!edits.is_empty()).then(|| splice(buf, edits))
}

/// Copies a message with new fields in place of some old ones.
fn splice(buf: &[u8], edits: Vec<(Range<usize>, Option<Field>)>) -> Vec<u8> {
    let removed: usize = edits.iter().map(|(old, _)| old.len()).sum();
    let added: usize = edits.iter().filter_map(|(_, new)| new.as_ref()).map(max_encoded_len).sum();
    let mut out = Vec::with_capacity(buf.len() - removed + added);
    let mut copied = 0;
    for (old, new) in edits {
        out.extend_from_slice(&buf[copied..old.start]);
        copied = old.end;
        if let Some(field) = new {
            encode_field_into(&field, &mut out);
        }
    }
    out.extend_from_slice(&buf[copied..]);
    out
}

/// Edits only the fields numbered `num`.
pub fn map_field<'a>(buf: &'a [u8], num: u32, mut f: impl FnMut(&'a [u8]) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    edit_fields(buf, |n, val| if n == num { f(val).into() } else { Edit::Keep })
}

/// Edits every message reachable through `path`.
pub fn map_at(buf: &[u8], path: &[u32], f: &mut dyn FnMut(&[u8]) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    let Some((&num, rest)) = path.split_first() else { return f(buf) };
    map_field(buf, num, |val| map_at(val, rest, f))
}

/// Removes the bytes fields that match `drop`.
pub fn drop_fields(buf: &[u8], mut drop: impl FnMut(u32, &[u8]) -> bool) -> Option<Vec<u8>> {
    edit_fields(buf, |num, val| if drop(num, val) { Edit::Drop } else { Edit::Keep })
}

/// Sets each field in `updates`, appending the ones that are missing.
pub fn set_fields(buf: &[u8], updates: &[Field<'_>]) -> Option<Vec<u8>> {
    let mut fields = decode_fields(buf).ok()?;
    let mut changed = false;
    for new in updates {
        let mut seen = false;
        for old in fields.iter_mut().filter(|f| f.number == new.number) {
            if std::mem::discriminant(&old.value) == std::mem::discriminant(&new.value) {
                seen = true;
                changed |= *old != *new;
                old.value = new.value.clone();
            }
        }
        if !seen {
            fields.push(new.clone());
            changed = true;
        }
    }
    changed.then(|| encode_fields(&fields))
}

/// Edits a message tree. A subtree is skipped unless it contains one of `needles` (when given).
/// Returns the new bytes and the number of edits, or `None` when nothing changed.
pub fn walk_bytes(
    buf: &[u8],
    max_depth: u8,
    needles: &[&[u8]],
    visit: &mut dyn FnMut(u32, &[u8]) -> Edit,
) -> Option<(Vec<u8>, u64)> {
    fn walk(
        buf: &[u8],
        depth_left: u8,
        needles: &[&[u8]],
        visit: &mut dyn FnMut(u32, &[u8]) -> Edit,
        hits: &mut u64,
    ) -> Option<Vec<u8>> {
        if !needles.is_empty() && !has_any(buf, needles) {
            return None;
        }
        edit_fields(buf, |num, val| match visit(num, val) {
            Edit::Descend if depth_left > 0 && val.len() > 3 => walk(val, depth_left - 1, needles, visit, hits).into(),
            Edit::Keep | Edit::Descend => Edit::Keep,
            edit => {
                *hits += 1;
                edit
            }
        })
    }
    let mut hits = 0;
    walk(buf, max_depth, needles, visit, &mut hits).map(|out| (out, hits))
}

pub fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    memmem::find(haystack, needle).is_some()
}

pub fn has_any(haystack: &[u8], needles: &[&[u8]]) -> bool {
    needles.iter().any(|n| contains_bytes(haystack, n))
}

/// Like `has_any`, for word lists from the rules file. Blank words never match.
pub fn has_any_word(haystack: &[u8], words: &[String]) -> bool {
    words.iter().any(|word| !word.is_empty() && contains_bytes(haystack, word.as_bytes()))
}
