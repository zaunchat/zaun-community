//! GIF87a and GIF89a: the logical screen, then extension and image blocks walked to the
//! trailer, with nothing after it. Pixel data is skipped by its sub-block lengths, never
//! decompressed.

use super::read::Reader;
use super::{Format, ImageError, ImageInfo};

/// The application extensions an animation needs (looping); any other is metadata.
const LOOPING: &[&[u8]] = &[b"NETSCAPE2.0", b"ANIMEXTS1.0"];

/// A block of the stream and whether a stripped copy keeps it.
struct Block {
    start: usize,
    end: usize,
    keep: bool,
    image: bool,
}

/// Skips data sub-blocks up to and including the zero-length terminator; returns the first.
fn sub_blocks<'a>(r: &mut Reader<'a>) -> Result<Option<&'a [u8]>, ImageError> {
    let mut first = None;
    loop {
        let n = usize::from(r.u8()?);
        if n == 0 {
            return Ok(first);
        }
        let data = r.take(n)?;
        first.get_or_insert(data);
    }
}

/// The screen size and every block after the header and global colour table.
fn walk(bytes: &[u8]) -> Result<(u16, u16, usize, Vec<Block>), ImageError> {
    let mut r = Reader::new(bytes);
    r.take(6)?;
    let (width, height) = (r.u16_le()?, r.u16_le()?);
    let packed = r.u8()?;
    r.take(2)?;
    if packed & 0x80 != 0 {
        r.take(3usize << ((packed & 7) + 1))?;
    }
    let head = r.pos();
    let mut blocks = Vec::new();
    loop {
        let start = r.pos();
        let (keep, image) = match r.u8()? {
            0x3b => break,
            0x21 => {
                let label = r.u8()?;
                let first = sub_blocks(&mut r)?;
                let keep = label == 0xf9
                    || (label == 0xff && first.is_some_and(|id| LOOPING.contains(&id)));
                (keep, false)
            }
            0x2c => {
                let (left, top) = (r.u16_le()?, r.u16_le()?);
                let (w, h) = (r.u16_le()?, r.u16_le()?);
                if u32::from(left) + u32::from(w) > u32::from(width)
                    || u32::from(top) + u32::from(h) > u32::from(height)
                {
                    return Err(ImageError::Malformed("a frame outside the screen"));
                }
                let local = r.u8()?;
                if local & 0x80 != 0 {
                    r.take(3usize << ((local & 7) + 1))?;
                }
                r.u8()?; // LZW minimum code size
                sub_blocks(&mut r)?;
                (true, true)
            }
            _ => return Err(ImageError::Malformed("unknown block")),
        };
        blocks.push(Block {
            start,
            end: r.pos(),
            keep,
            image,
        });
    }
    if !r.done() {
        return Err(ImageError::Malformed("bytes after the trailer"));
    }
    Ok((width, height, head, blocks))
}

pub(super) fn inspect(bytes: &[u8]) -> Result<ImageInfo, ImageError> {
    let (width, height, _, blocks) = walk(bytes)?;
    if blocks.iter().any(|b| !b.keep) {
        return Err(ImageError::Metadata);
    }
    let frames = blocks.iter().filter(|b| b.image).count();
    if frames == 0 {
        return Err(ImageError::Malformed("no image"));
    }
    Ok(ImageInfo {
        format: Format::Gif,
        width: u32::from(width),
        height: u32::from(height),
        animated: frames > 1,
    })
}

pub(super) fn strip(bytes: &[u8]) -> Result<Vec<u8>, ImageError> {
    let (_, _, head, blocks) = walk(bytes)?;
    let mut out = bytes[..head].to_vec();
    for b in blocks.iter().filter(|b| b.keep) {
        out.extend_from_slice(&bytes[b.start..b.end]);
    }
    out.push(0x3b);
    Ok(out)
}
