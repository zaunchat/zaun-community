//! WebP: a RIFF container whose size matches the file, then `VP8 `, `VP8L` or an extended
//! `VP8X` file walked chunk by chunk to the end.

use super::read::{Reader, u24_le};
use super::{Format, ImageError, ImageInfo};

/// The chunks an extended file's picture needs; `EXIF`, `XMP ` and unknown ones are not.
const KEPT: &[&[u8; 4]] = &[
    b"VP8X", b"VP8 ", b"VP8L", b"ALPH", b"ANIM", b"ANMF", b"ICCP",
];

/// VP8X flags: animation, EXIF, XMP.
const ANIMATION: u8 = 0x02;
const EXIF: u8 = 0x08;
const XMP: u8 = 0x04;

struct Chunk {
    kind: [u8; 4],
    start: usize,
    data: usize,
    end: usize,
}

fn chunks(bytes: &[u8]) -> Result<Vec<Chunk>, ImageError> {
    let mut r = Reader::new(bytes);
    r.take(4)?;
    let riff = usize::try_from(r.u32_le()?).map_err(|_| ImageError::Malformed("RIFF size"))?;
    if riff.checked_add(8) != Some(bytes.len()) {
        return Err(ImageError::Malformed("the RIFF size is not the file's"));
    }
    r.take(4)?;
    let mut out = Vec::new();
    while !r.done() {
        let start = r.pos();
        let mut kind = [0u8; 4];
        kind.copy_from_slice(r.take(4)?);
        let len = usize::try_from(r.u32_le()?).map_err(|_| ImageError::Malformed("chunk"))?;
        let data = r.pos();
        r.take(len)?;
        if len % 2 == 1 {
            r.take(1)?;
        }
        out.push(Chunk {
            kind,
            start,
            data,
            end: r.pos(),
        });
    }
    Ok(out)
}

/// The size a `VP8 ` or `VP8L` bitstream's header gives.
fn bitstream_size(kind: &[u8; 4], d: &[u8]) -> Result<(u32, u32), ImageError> {
    let mut r = Reader::new(d);
    if kind == b"VP8 " {
        r.take(3)?;
        if r.take(3)? != [0x9d, 0x01, 0x2a] {
            return Err(ImageError::Malformed("no VP8 start code"));
        }
        let w = u32::from(r.u16_le()? & 0x3fff);
        Ok((w, u32::from(r.u16_le()? & 0x3fff)))
    } else {
        if r.u8()? != 0x2f {
            return Err(ImageError::Malformed("no VP8L signature"));
        }
        let bits = r.u32_le()?;
        Ok(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
    }
}

pub(super) fn inspect(bytes: &[u8]) -> Result<ImageInfo, ImageError> {
    let all = chunks(bytes)?;
    let first = all.first().ok_or(ImageError::Malformed("no chunk"))?;
    let body = |c: &Chunk| &bytes[c.data..c.end];
    if &first.kind != b"VP8X" {
        if all.len() != 1 || !matches!(&first.kind, b"VP8 " | b"VP8L") {
            return Err(ImageError::Malformed("a simple file has one bitstream"));
        }
        let (width, height) = bitstream_size(&first.kind, body(first))?;
        return Ok(ImageInfo {
            format: Format::Webp,
            width,
            height,
            animated: false,
        });
    }
    if all.iter().any(|c| !KEPT.contains(&&c.kind)) {
        return Err(ImageError::Metadata);
    }
    let mut r = Reader::new(body(first));
    let flags = r.u8()?;
    r.take(3)?;
    let (w, h) = (u24_le(r.take(3)?), u24_le(r.take(3)?));
    if flags & (EXIF | XMP) != 0 {
        return Err(ImageError::Metadata);
    }
    let animated = flags & ANIMATION != 0;
    let has = |k: &[u8; 4]| all.iter().any(|c| &c.kind == k);
    if animated != (has(b"ANIM") && has(b"ANMF")) {
        return Err(ImageError::Malformed("animation flag and frames disagree"));
    }
    if !animated && !has(b"VP8 ") && !has(b"VP8L") {
        return Err(ImageError::Malformed("no bitstream"));
    }
    Ok(ImageInfo {
        format: Format::Webp,
        width: w + 1,
        height: h + 1,
        animated,
    })
}

pub(super) fn strip(bytes: &[u8]) -> Result<Vec<u8>, ImageError> {
    let all = chunks(bytes)?;
    let mut out = b"RIFF\0\0\0\0WEBP".to_vec();
    for c in &all {
        let simple = !all.first().is_some_and(|f| &f.kind == b"VP8X");
        if !simple && !KEPT.contains(&&c.kind) {
            continue;
        }
        let at = out.len();
        out.extend_from_slice(&bytes[c.start..c.end]);
        if &c.kind == b"VP8X" && out.len() > at + 8 {
            out[at + 8] &= !(EXIF | XMP);
        }
    }
    let riff = u32::try_from(out.len() - 8).map_err(|_| ImageError::Malformed("too large"))?;
    out[4..8].copy_from_slice(&riff.to_le_bytes());
    Ok(out)
}
