//! Places in an Ogg Opus file read by ranges ([`RangeSource`]): its length (the last page's
//! granule position) and the page a time starts on (bisection on granule positions). The
//! bytes are untrusted: pages are found by their capture pattern and kept only when their
//! CRC matches, and every read is a bounded window.

use std::io::{self, Read};

use super::ogg::crc32;
use super::track::RangeSource;

/// Bytes read around one probe: enough for any whole page (at most 65 307 bytes).
pub(crate) const WINDOW: u64 = 128 << 10;
/// A granule position meaning "no packet ends on this page".
const NO_GRANULE: u64 = u64::MAX;

/// A page found in a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Page {
    /// Its absolute offset.
    pub(crate) at: u64,
    pub(crate) serial: u32,
    pub(crate) granule: u64,
}

/// The whole page at the start of `b`, if one is there and its CRC matches: its length.
fn page_len(b: &[u8]) -> Option<usize> {
    let head = b.get(..27)?;
    if &head[..4] != b"OggS" || head[4] != 0 {
        return None;
    }
    let segs = usize::from(head[26]);
    let lacing = b.get(27..27 + segs)?;
    let len = 27 + segs + lacing.iter().map(|&l| usize::from(l)).sum::<usize>();
    let whole = b.get(..len)?;
    let mut copy = whole.to_vec();
    copy[22..26].fill(0);
    let crc = u32::from_le_bytes([head[22], head[23], head[24], head[25]]);
    (crc32(&copy) == crc).then_some(len)
}

/// Every whole, valid page in `buf`, which starts at absolute offset `base`.
pub(crate) fn pages(buf: &[u8], base: u64) -> Vec<Page> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(rel) = buf
        .get(i..)
        .and_then(|rest| rest.windows(4).position(|w| w == b"OggS"))
    {
        let at = i + rel;
        let rest = buf.get(at..).unwrap_or_default();
        match page_len(rest) {
            Some(len) => {
                let g = rest.get(6..14).map_or([0; 8], |s| {
                    let mut a = [0u8; 8];
                    a.copy_from_slice(s);
                    a
                });
                let s = rest
                    .get(14..18)
                    .map_or([0; 4], |s| [s[0], s[1], s[2], s[3]]);
                out.push(Page {
                    at: base + at as u64,
                    serial: u32::from_le_bytes(s),
                    granule: u64::from_le_bytes(g),
                });
                i = at + len;
            }
            None => i = at + 1,
        }
    }
    out
}

/// Up to `max` bytes from `offset`.
fn window(src: &mut dyn RangeSource, offset: u64, max: u64) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    src.open_at(offset)?.take(max).read_to_end(&mut buf)?;
    Ok(buf)
}

/// The last granule position of stream `serial` in a file of `size` bytes.
pub(crate) fn last_granule(
    src: &mut dyn RangeSource,
    size: u64,
    serial: u32,
) -> io::Result<Option<u64>> {
    let from = size.saturating_sub(WINDOW);
    let buf = window(src, from, WINDOW)?;
    Ok(pages(&buf, from)
        .iter()
        .filter(|p| p.serial == serial && p.granule != NO_GRANULE)
        .map(|p| p.granule)
        .max())
}

/// Where to start reading stream `serial` for granule `target`: the offset of the first page
/// that ends after it (so its first packet starts at or before it, by less than a page), and the granule before that page (where its first packet
/// starts). `None` past the end.
pub(crate) fn seek_point(
    src: &mut dyn RangeSource,
    size: u64,
    serial: u32,
    target: u64,
) -> io::Result<Option<(u64, u64)>> {
    let ours = |p: &Page| p.serial == serial && p.granule != NO_GRANULE;
    let (mut lo, mut hi) = (0u64, size);
    // Each step halves the span; 40 covers any file the cap allows.
    for _ in 0..40 {
        if hi - lo <= WINDOW {
            break;
        }
        let mid = lo + (hi - lo) / 2;
        let buf = window(src, mid, WINDOW)?;
        match pages(&buf, mid).into_iter().find(|p| ours(p)) {
            Some(p) if p.granule <= target => lo = p.at,
            _ => hi = mid,
        }
    }
    let buf = window(src, lo, hi - lo + WINDOW)?;
    let found: Vec<Page> = pages(&buf, lo).into_iter().filter(|p| ours(p)).collect();
    Ok(found.iter().position(|p| p.granule > target).map(|i| {
        let before = i
            .checked_sub(1)
            .and_then(|j| found.get(j))
            .map_or(0, |p| p.granule);
        (found[i].at, before)
    }))
}
