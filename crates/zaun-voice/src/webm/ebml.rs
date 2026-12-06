//! EBML (RFC 8794) pieces for the WebM reader: element headers from a stream, and children of
//! a buffered element. Every size is checked against what is there.

use std::io::{self, Read};

use super::Facts;
use super::elements::{CUES, bad};

/// A reader that knows its absolute offset.
pub(crate) struct Counting<R> {
    r: R,
    at: u64,
}

impl<R> Counting<R> {
    pub(crate) const fn new(r: R, at: u64) -> Self {
        Self { r, at }
    }

    pub(crate) const fn at(&self) -> u64 {
        self.at
    }
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.r.read(buf)?;
        self.at = self.at.saturating_add(n as u64);
        Ok(n)
    }
}

/// An element's id (with its marker) and size (`None`: unknown, all ones).
pub(crate) struct Header {
    pub(crate) id: u32,
    pub(crate) size: Option<u64>,
}

/// One byte, or `None` at a clean end.
fn byte(r: &mut impl Read) -> io::Result<Option<u8>> {
    let mut b = [0u8; 1];
    loop {
        match r.read(&mut b) {
            Ok(0) => return Ok(None),
            Ok(_) => return Ok(Some(b[0])),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// A variable-length integer as written (marker kept) and its length; `None` at a clean end.
fn vint(r: &mut impl Read) -> io::Result<Option<(u64, u64)>> {
    let Some(first) = byte(r)? else {
        return Ok(None);
    };
    let len = first.leading_zeros() + 1;
    if len > 8 {
        return Err(bad("a malformed WebM number"));
    }
    let mut v = u64::from(first);
    for _ in 1..len {
        let b = byte(r)?.ok_or_else(|| bad("a truncated WebM number"))?;
        v = (v << 8) | u64::from(b);
    }
    Ok(Some((v, u64::from(len))))
}

/// A variable-length integer that must be there.
pub(crate) fn read_vint(r: &mut impl Read) -> io::Result<(u64, u64)> {
    vint(r)?.ok_or_else(|| bad("a truncated WebM block"))
}

/// The value of a vint (marker removed).
pub(crate) const fn vint_value(raw: u64, len: u64) -> u64 {
    raw & !(1u64 << (7 * len))
}

impl Header {
    /// The next element header; `None` at a clean end.
    pub(crate) fn read(r: &mut impl Read) -> io::Result<Option<Self>> {
        let Some((id, id_len)) = vint(r)? else {
            return Ok(None);
        };
        if id_len > 4 {
            return Err(bad("a malformed WebM element id"));
        }
        let (raw, len) = vint(r)?.ok_or_else(|| bad("a truncated WebM element"))?;
        let value = vint_value(raw, len);
        let unknown = (1u64 << (7 * len)) - 1;
        Ok(Some(Self {
            id: u32::try_from(id).map_err(|_| bad("a malformed WebM element id"))?,
            size: (value != unknown).then_some(value),
        }))
    }
}

/// An element's body, at most `cap` bytes (read as it arrives, never sized from the header).
pub(crate) fn read_body(r: &mut impl Read, size: Option<u64>, cap: u64) -> io::Result<Vec<u8>> {
    let size = size.ok_or_else(|| bad("a WebM element of unknown size"))?;
    if size > cap {
        return Err(bad("a WebM element is too large"));
    }
    let mut body = Vec::new();
    r.take(size).read_to_end(&mut body)?;
    if body.len() as u64 != size {
        return Err(bad("a truncated WebM element"));
    }
    Ok(body)
}

/// Reads past `n` bytes.
pub(crate) fn skip(r: &mut impl Read, n: u64) -> io::Result<()> {
    if io::copy(&mut r.take(n), &mut io::sink())? == n {
        Ok(())
    } else {
        Err(bad("a truncated WebM element"))
    }
}

/// A big-endian unsigned integer (up to 8 bytes; more is read as its low 8).
pub(crate) fn uint(b: &[u8]) -> u64 {
    b.iter().fold(0u64, |v, &x| (v << 8) | u64::from(x))
}

/// A 4- or 8-byte float.
fn float(b: &[u8]) -> Option<f64> {
    match b.len() {
        4 => Some(f64::from(f32::from_be_bytes(b.try_into().ok()?))),
        8 => Some(f64::from_be_bytes(b.try_into().ok()?)),
        _ => None,
    }
}

/// The children of a buffered element: (id, body). Stops at the first malformed one.
pub(crate) fn children(mut b: &[u8]) -> Vec<(u32, &[u8])> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let mut r = b;
        let Ok(Some(h)) = Header::read(&mut r) else {
            break;
        };
        let used = b.len() - r.len();
        let Some(size) = h.size.and_then(|s| usize::try_from(s).ok()) else {
            break;
        };
        let Some(body) = b.get(used..used.saturating_add(size)) else {
            break;
        };
        out.push((h.id, body));
        b = b.get(used + size..).unwrap_or_default();
    }
    out
}

/// `Info`: the timecode scale and the duration.
pub(crate) fn info(body: &[u8], facts: &mut Facts) {
    let mut duration = None;
    for (id, b) in children(body) {
        match id {
            0x2A_D7B1 if !b.is_empty() => facts.scale_ns = uint(b).max(1),
            0x4489 => duration = float(b),
            _ => {}
        }
    }
    facts.duration_ms = duration
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(|d| (d * facts.scale_ns as f64 / 1e6) as u64);
}

/// `Tracks`: the number of the first `A_OPUS` track.
pub(crate) fn opus_track(body: &[u8]) -> Option<u64> {
    children(body)
        .into_iter()
        .filter(|(id, _)| *id == 0xAE)
        .find_map(|(_, entry)| {
            let fields = children(entry);
            let codec = fields.iter().find(|(id, _)| *id == 0x86)?.1;
            let number = fields.iter().find(|(id, _)| *id == 0xD7)?.1;
            (codec == b"A_OPUS").then(|| uint(number))
        })
}

/// `SeekHead`: where `Cues` is, relative to the Segment's data.
pub(crate) fn cues_position(body: &[u8]) -> Option<u64> {
    children(body)
        .into_iter()
        .filter(|(id, _)| *id == 0x4DBB)
        .find_map(|(_, seek)| {
            let fields = children(seek);
            let id = fields.iter().find(|(i, _)| *i == 0x53AB)?.1;
            let pos = fields.iter().find(|(i, _)| *i == 0x53AC)?.1;
            (uint(id) == u64::from(CUES)).then(|| uint(pos))
        })
}

/// `Cues`: (time ms, absolute cluster offset) of the Opus track, in time order.
pub(crate) fn cues(body: &[u8], facts: &Facts) -> Vec<(u64, u64)> {
    let (Some(seg), Some(track)) = (facts.segment, facts.track) else {
        return Vec::new();
    };
    let mut out: Vec<(u64, u64)> = children(body)
        .into_iter()
        .filter(|(id, _)| *id == 0xBB)
        .filter_map(|(_, point)| {
            let fields = children(point);
            let time = uint(fields.iter().find(|(i, _)| *i == 0xB3)?.1);
            let pos = fields
                .iter()
                .filter(|(i, _)| *i == 0xB7)
                .find_map(|(_, p)| {
                    let f = children(p);
                    let t = f
                        .iter()
                        .find(|(i, _)| *i == 0xF7)
                        .map_or(track, |x| uint(x.1));
                    let c = uint(f.iter().find(|(i, _)| *i == 0xF1)?.1);
                    (t == track).then_some(c)
                })?;
            Some((
                time.saturating_mul(facts.scale_ns) / 1_000_000,
                seg.saturating_add(pos),
            ))
        })
        .collect();
    out.sort_unstable();
    out
}

/// The frames of a block body after its flags, by its lacing.
pub(crate) fn frames(flags: u8, b: &[u8]) -> io::Result<Vec<Vec<u8>>> {
    let short = || bad("a malformed WebM lacing");
    let lacing = (flags >> 1) & 0b11;
    if lacing == 0 {
        return Ok(vec![b.to_vec()]);
    }
    let (&count, mut rest) = b.split_first().ok_or_else(short)?;
    let count = usize::from(count) + 1;
    let mut sizes = Vec::with_capacity(count);
    match lacing {
        // Xiph: each size as a run of 255s and a final byte.
        1 => {
            for _ in 1..count {
                let mut size = 0usize;
                loop {
                    let (&x, r) = rest.split_first().ok_or_else(short)?;
                    rest = r;
                    size += usize::from(x);
                    if x != 255 {
                        break;
                    }
                }
                sizes.push(size);
            }
        }
        // Fixed: equal frames.
        2 => {
            if rest.len() % count != 0 {
                return Err(short());
            }
            sizes = vec![rest.len() / count; count - 1];
        }
        // EBML: the first size, then signed differences.
        _ => {
            let mut r = rest;
            let (raw, len) = read_vint(&mut r)?;
            let mut size = i64::try_from(vint_value(raw, len)).map_err(|_| short())?;
            sizes.push(usize::try_from(size).map_err(|_| short())?);
            for _ in 2..count {
                let (raw, len) = read_vint(&mut r)?;
                let bias = (1i64 << (7 * len - 1)) - 1;
                let diff = i64::try_from(vint_value(raw, len)).map_err(|_| short())? - bias;
                size = size.checked_add(diff).ok_or_else(short)?;
                sizes.push(usize::try_from(size).map_err(|_| short())?);
            }
            rest = r;
        }
    }
    let mut out = Vec::with_capacity(count);
    for size in sizes {
        let (frame, r) = rest.split_at_checked(size).ok_or_else(short)?;
        out.push(frame.to_vec());
        rest = r;
    }
    out.push(rest.to_vec());
    Ok(out)
}
