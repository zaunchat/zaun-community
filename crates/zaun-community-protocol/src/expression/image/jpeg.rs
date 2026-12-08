//! JPEG (baseline or progressive): `SOI`, marker segments walked to the first scan, each
//! scan's entropy-coded data skipped to the next marker, and `EOI` last with nothing after
//! it. Only markers are read; nothing is decoded. Avatars only (specification §8.3): custom
//! emoji and stickers take no JPEG.

use super::read::Reader;
use super::{Format, ImageError, ImageInfo};

/// `SOI`, the first two bytes.
pub(super) const SIGNATURE: &[u8] = b"\xff\xd8";

/// The `APPn` segments a picture needs, by marker and identifier: JFIF/JFXX, an ICC profile
/// (colours) and Adobe's (the colour transform). Any other `APPn` (EXIF, XMP, IPTC, MPF, …)
/// and every comment is metadata.
const KEPT_APP: &[(u8, &[u8])] = &[
    (0xe0, b"JFIF\0"),
    (0xe0, b"JFXX\0"),
    (0xe2, b"ICC_PROFILE\0"),
    (0xee, b"Adobe"),
];

/// One segment: where its bytes (marker, length, payload and, for a scan, the
/// entropy-coded data after it) are.
struct Segment {
    start: usize,
    end: usize,
    metadata: bool,
}

/// Whether `marker` starts a frame (`SOF0`–`SOF15` but `DHT`, `JPG` and `DAC`).
const fn is_frame(marker: u8) -> bool {
    matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc)
}

/// The end of the entropy-coded data that starts at `from`: the next marker that is neither
/// a stuffed `FF 00`, a restart marker nor fill.
fn scan_end(bytes: &[u8], from: usize) -> Result<usize, ImageError> {
    let mut i = from;
    while i + 1 < bytes.len() {
        if bytes[i] != 0xff {
            i += 1;
            continue;
        }
        match bytes[i + 1] {
            0x00 | 0xd0..=0xd7 => i += 2,
            0xff => i += 1,
            _ => return Ok(i),
        }
    }
    Err(ImageError::Malformed("no EOI"))
}

/// Every segment after `SOI`, and the frame's size.
fn walk(bytes: &[u8]) -> Result<(Vec<Segment>, (u32, u32)), ImageError> {
    let mut r = Reader::new(bytes);
    if r.take(2)? != SIGNATURE {
        return Err(ImageError::Unsupported);
    }
    let (mut out, mut size, mut scanned) = (Vec::new(), None, false);
    loop {
        let start = r.pos();
        if r.u8()? != 0xff {
            return Err(ImageError::Malformed("not a marker"));
        }
        let mut marker = r.u8()?;
        while marker == 0xff {
            marker = r.u8()?;
        }
        match marker {
            0xd9 => {
                if !r.done() {
                    return Err(ImageError::Malformed("bytes after EOI"));
                }
                break;
            }
            0xd8 | 0x00 | 0xd0..=0xd7 | 0x01 => {
                return Err(ImageError::Malformed("a marker out of place"));
            }
            _ => {}
        }
        let len = usize::from(r.u16_be()?);
        let payload = r.take(len.checked_sub(2).ok_or(ImageError::Malformed("segment"))?)?;
        let metadata = match marker {
            0xe0..=0xef => !KEPT_APP
                .iter()
                .any(|(m, id)| *m == marker && payload.starts_with(id)),
            0xfe => true,
            _ => false,
        };
        if is_frame(marker) {
            if size.is_some() {
                return Err(ImageError::Malformed("two frames"));
            }
            let mut f = Reader::new(payload);
            f.u8()?;
            let height = u32::from(f.u16_be()?);
            let width = u32::from(f.u16_be()?);
            size = Some((width, height));
        }
        let mut end = r.pos();
        if marker == 0xda {
            if size.is_none() {
                return Err(ImageError::Malformed("a scan before the frame"));
            }
            end = scan_end(bytes, end)?;
            r.take(end - r.pos())?;
            scanned = true;
        }
        out.push(Segment {
            start,
            end,
            metadata,
        });
    }
    match size {
        Some(size) if scanned => Ok((out, size)),
        _ => Err(ImageError::Malformed("no frame or scan")),
    }
}

pub(super) fn inspect(bytes: &[u8]) -> Result<ImageInfo, ImageError> {
    let (segments, (width, height)) = walk(bytes)?;
    if segments.iter().any(|s| s.metadata) {
        return Err(ImageError::Metadata);
    }
    Ok(ImageInfo {
        format: Format::Jpeg,
        width,
        height,
        animated: false,
    })
}

pub(super) fn strip(bytes: &[u8]) -> Result<Vec<u8>, ImageError> {
    let (segments, _) = walk(bytes)?;
    let mut out = SIGNATURE.to_vec();
    for s in segments.iter().filter(|s| !s.metadata) {
        out.extend_from_slice(&bytes[s.start..s.end]);
    }
    out.extend_from_slice(b"\xff\xd9");
    Ok(out)
}
