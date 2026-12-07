//! PNG and APNG: the signature, `IHDR` first, chunks walked to `IEND` with nothing after it.

use super::read::Reader;
use super::{Format, ImageError, ImageInfo};

pub(super) const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// The chunks a picture needs; any other chunk is metadata or unknown, and refused.
const KEPT: &[&[u8; 4]] = &[
    b"IHDR", b"PLTE", b"IDAT", b"IEND", b"tRNS", b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"sBIT",
    b"bKGD", b"pHYs", b"acTL", b"fcTL", b"fdAT",
];

/// One chunk: its type and where its bytes (length, type, data, CRC) are.
struct Chunk {
    kind: [u8; 4],
    start: usize,
    end: usize,
}

/// Every chunk, checking the order the format requires.
fn chunks(bytes: &[u8]) -> Result<Vec<Chunk>, ImageError> {
    let mut r = Reader::new(bytes);
    if r.take(SIGNATURE.len())? != SIGNATURE {
        return Err(ImageError::Unsupported);
    }
    let mut out: Vec<Chunk> = Vec::new();
    while !r.done() {
        let start = r.pos();
        let len = usize::try_from(r.u32_be()?).map_err(|_| ImageError::Malformed("chunk"))?;
        let mut kind = [0u8; 4];
        kind.copy_from_slice(r.take(4)?);
        r.take(len)?;
        r.take(4)?; // CRC
        if out.is_empty() && (&kind != b"IHDR" || len != 13) {
            return Err(ImageError::Malformed("IHDR must come first"));
        }
        if out.last().is_some_and(|c| &c.kind == b"IEND") {
            return Err(ImageError::Malformed("bytes after IEND"));
        }
        out.push(Chunk {
            kind,
            start,
            end: r.pos(),
        });
    }
    if !out.last().is_some_and(|c| &c.kind == b"IEND") {
        return Err(ImageError::Malformed("no IEND"));
    }
    if !out.iter().any(|c| &c.kind == b"IDAT") {
        return Err(ImageError::Malformed("no image data"));
    }
    Ok(out)
}

pub(super) fn inspect(bytes: &[u8]) -> Result<ImageInfo, ImageError> {
    let all = chunks(bytes)?;
    if all.iter().any(|c| !KEPT.contains(&&c.kind)) {
        return Err(ImageError::Metadata);
    }
    let mut ihdr = Reader::new(&bytes[SIGNATURE.len() + 8..]);
    let width = ihdr.u32_be()?;
    let height = ihdr.u32_be()?;
    let first_idat = all.iter().position(|c| &c.kind == b"IDAT");
    let actl = all.iter().position(|c| &c.kind == b"acTL");
    // An `acTL` after the image data is not an animation control (APNG specification).
    let animated = matches!((actl, first_idat), (Some(a), Some(d)) if a < d);
    Ok(ImageInfo {
        format: Format::Png,
        width,
        height,
        animated,
    })
}

pub(super) fn strip(bytes: &[u8]) -> Result<Vec<u8>, ImageError> {
    let all = chunks(bytes)?;
    let mut out = SIGNATURE.to_vec();
    for c in all.iter().filter(|c| KEPT.contains(&&c.kind)) {
        out.extend_from_slice(&bytes[c.start..c.end]);
    }
    Ok(out)
}
