//! Packs and unpacks message bodies with the zlib that is part of Android.

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};

use bytes::Bytes;

/// No real response comes close. This stops small bodies that unpack to gigabytes.
const MAX_UNPACKED: usize = 32 * 1024 * 1024;
const CHUNK: usize = 32 * 1024;

const GZIP: c_int = 16 + 15;
const ZLIB: c_int = 15;
const RAW: c_int = -15;

/// Unpacks a body packed the way the `Content-Encoding` header says.
pub fn decompress_body(encoding: &str, packed: &Bytes) -> Result<Bytes, String> {
    match encoding.trim().to_ascii_lowercase().as_str() {
        _ if packed.is_empty() => Ok(Bytes::new()),
        "" | "identity" => Ok(packed.clone()),
        "gzip" | "x-gzip" => inflate_all(packed, GZIP, MAX_UNPACKED).map(Bytes::from),
        // Servers disagree on what "deflate" means, so both forms are tried.
        "deflate" => {
            inflate_all(packed, ZLIB, MAX_UNPACKED).or_else(|_| inflate_raw(packed, MAX_UNPACKED)).map(Bytes::from)
        }
        other => Err(format!("unsupported Content-Encoding: {other}")),
    }
}

/// Packs a body the same way again. Speed matters more than size here.
pub fn compress_body(encoding: &str, body: Vec<u8>) -> Result<Vec<u8>, String> {
    match encoding.trim().to_ascii_lowercase().as_str() {
        "" | "identity" => Ok(body),
        "gzip" | "x-gzip" => deflate_all(&body, GZIP),
        "deflate" => deflate_all(&body, ZLIB),
        other => Err(format!("unsupported Content-Encoding: {other}")),
    }
}

/// Unpacks a stream without header or checksum, as found in ZIP files.
pub fn inflate_raw(packed: &[u8], max_out: usize) -> Result<Vec<u8>, String> {
    inflate_all(packed, RAW, max_out)
}

#[cfg(test)]
pub fn deflate_raw(data: &[u8]) -> Result<Vec<u8>, String> {
    deflate_all(data, RAW)
}

/// Unpacks a body while it is still arriving.
pub struct Unpacker(Option<Stream>);

impl Unpacker {
    /// `None` when bodies with this `Content-Encoding` cannot be read.
    pub fn new(encoding: &str) -> Option<Self> {
        match encoding {
            "" | "identity" => Some(Self(None)),
            "gzip" | "x-gzip" => Stream::inflating(GZIP).ok().map(|stream| Self(Some(stream))),
            _ => None,
        }
    }

    /// Adds everything that can be read so far to the end of `out`.
    pub fn feed(&mut self, packed: &[u8], out: &mut Vec<u8>) -> Result<(), String> {
        match &mut self.0 {
            Some(stream) => stream.inflate(packed, out, MAX_UNPACKED),
            None => {
                out.extend_from_slice(packed);
                Ok(())
            }
        }
    }

    /// Whether the body has ended where its sender meant it to.
    pub fn is_complete(&self) -> bool {
        self.0.as_ref().is_none_or(|stream| stream.has_ended)
    }
}

fn inflate_all(packed: &[u8], window_bits: c_int, max_out: usize) -> Result<Vec<u8>, String> {
    let mut stream = Stream::inflating(window_bits)?;
    let mut out = buffer(packed.len().saturating_mul(4).min(max_out));
    stream.inflate(packed, &mut out, max_out)?;
    if stream.has_ended {
        Ok(out)
    } else {
        Err("truncated compressed stream".into())
    }
}

fn deflate_all(data: &[u8], window_bits: c_int) -> Result<Vec<u8>, String> {
    let mut out = buffer(data.len() / 2);
    Stream::deflating(window_bits)?.run(data, |z| unsafe { deflate(z, Z_FINISH) }, &mut out, usize::MAX)?;
    Ok(out)
}

/// Packs each part so that it can be unpacked before the next one is there, as YouTube does.
#[cfg(test)]
pub fn pack_parts(parts: &[&[u8]]) -> Vec<Vec<u8>> {
    const Z_SYNC_FLUSH: c_int = 2;
    let mut stream = Stream::deflating(GZIP).unwrap();
    let mut pack = |part: &[u8], flush| {
        let mut out = Vec::new();
        stream.run(part, |z| unsafe { deflate(z, flush) }, &mut out, usize::MAX).unwrap();
        out
    };
    let mut packed: Vec<_> = parts.iter().map(|part| pack(part, Z_SYNC_FLUSH)).collect();
    packed.push(pack(b"", Z_FINISH));
    packed
}

fn buffer(size: usize) -> Vec<u8> {
    Vec::with_capacity(size.clamp(CHUNK, 8 * 1024 * 1024))
}

/// A running zlib stream. It is boxed because zlib keeps its address.
struct Stream {
    z: Box<ZStream>,
    end: unsafe extern "C" fn(*mut ZStream) -> c_int,
    has_ended: bool,
}

// SAFETY: nothing else points to the stream, and zlib does not care which thread uses it.
unsafe impl Send for Stream {}

impl Stream {
    fn inflating(window_bits: c_int) -> Result<Self, String> {
        // SAFETY: the stream is zeroed as zlib asks, and `Stream` keeps it at one address.
        Self::new(inflateEnd, |z, size| unsafe { inflateInit2_(z, window_bits, zlibVersion(), size) })
    }

    fn deflating(window_bits: c_int) -> Result<Self, String> {
        const FASTEST: c_int = 1;
        const DEFLATED: c_int = 8;
        const DEFAULT_MEMORY: c_int = 8;
        const DEFAULT_STRATEGY: c_int = 0;
        // SAFETY: as above.
        Self::new(deflateEnd, |z, size| unsafe {
            deflateInit2_(z, FASTEST, DEFLATED, window_bits, DEFAULT_MEMORY, DEFAULT_STRATEGY, zlibVersion(), size)
        })
    }

    fn new(
        end: unsafe extern "C" fn(*mut ZStream) -> c_int,
        start: impl FnOnce(*mut ZStream, c_int) -> c_int,
    ) -> Result<Self, String> {
        // SAFETY: zlib asks for a zeroed structure, and null is valid for each of its pointers.
        let mut stream = Self { z: Box::new(unsafe { std::mem::zeroed() }), end, has_ended: false };
        match start(&mut *stream.z, size_of::<ZStream>() as c_int) {
            Z_OK => Ok(stream),
            code => Err(format!("zlib init failed ({code})")),
        }
    }

    fn inflate(&mut self, packed: &[u8], out: &mut Vec<u8>, max_out: usize) -> Result<(), String> {
        // Anything behind the end does not belong to the body.
        if self.has_ended {
            return Ok(());
        }
        self.run(packed, |z| unsafe { inflate(z, Z_NO_FLUSH) }, out, max_out)
    }

    /// Calls `step` until it has used all of `input`, and adds what it writes to `out`.
    fn run(
        &mut self,
        input: &[u8],
        step: impl Fn(*mut ZStream) -> c_int,
        out: &mut Vec<u8>,
        max_out: usize,
    ) -> Result<(), String> {
        self.z.avail_in = c_uint::try_from(input.len()).map_err(|_| "body too large")?;
        self.z.next_in = input.as_ptr();
        loop {
            out.reserve(CHUNK);
            let room = out.spare_capacity_mut();
            let size = room.len().min(c_uint::MAX as usize);
            (self.z.next_out, self.z.avail_out) = (room.as_mut_ptr().cast(), size as c_uint);
            let code = step(&mut *self.z);
            let written = size - self.z.avail_out as usize;
            // SAFETY: zlib has just written that many bytes behind the current end.
            unsafe { out.set_len(out.len() + written) };
            if out.len() > max_out {
                return Err("decompressed body exceeds safety limit".into());
            }
            match code {
                Z_STREAM_END => {
                    self.has_ended = true;
                    return Ok(());
                }
                Z_OK | Z_BUF_ERROR if written > 0 => {}
                Z_OK if self.z.avail_in > 0 => {}
                Z_OK | Z_BUF_ERROR => return Ok(()),
                code => return Err(format!("zlib error ({code})")),
            }
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: this is the matching end function. It accepts streams that failed to start.
        unsafe { (self.end)(&mut *self.z) };
    }
}

const Z_OK: c_int = 0;
const Z_STREAM_END: c_int = 1;
const Z_BUF_ERROR: c_int = -5;
const Z_NO_FLUSH: c_int = 0;
const Z_FINISH: c_int = 4;

#[repr(C)]
struct ZStream {
    next_in: *const u8,
    avail_in: c_uint,
    total_in: c_ulong,
    next_out: *mut u8,
    avail_out: c_uint,
    total_out: c_ulong,
    msg: *const c_char,
    state: *mut c_void,
    zalloc: *const c_void,
    zfree: *const c_void,
    opaque: *mut c_void,
    data_type: c_int,
    adler: c_ulong,
    reserved: c_ulong,
}

#[link(name = "z")]
extern "C" {
    fn zlibVersion() -> *const c_char;
    fn inflateInit2_(z: *mut ZStream, window_bits: c_int, version: *const c_char, size: c_int) -> c_int;
    fn inflate(z: *mut ZStream, flush: c_int) -> c_int;
    fn inflateEnd(z: *mut ZStream) -> c_int;
    fn deflateInit2_(
        z: *mut ZStream,
        level: c_int,
        method: c_int,
        window_bits: c_int,
        memory: c_int,
        strategy: c_int,
        version: *const c_char,
        size: c_int,
    ) -> c_int;
    fn deflate(z: *mut ZStream, flush: c_int) -> c_int;
    fn deflateEnd(z: *mut ZStream) -> c_int;
}
