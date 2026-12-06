//! [`Webm`]: Opus packets out of a WebM stream.

use std::collections::VecDeque;
use std::io;
use std::io::Read;

use super::cues::Facts;
use super::ebml::{Counting, Header, read_body, skip, uint, vint_value};
use super::elements::{
    BLOCK, BLOCK_GROUP, BLOCK_MAX, CLUSTER, CUES, CUES_MAX, HEAD_MAX, INFO, SEEK_HEAD, SEGMENT,
    SIMPLE_BLOCK, TIMECODE, TRACKS, bad,
};

/// Opus frames out of a WebM stream.
pub(crate) struct Webm<R> {
    r: Counting<R>,
    pub(crate) facts: Facts,
    /// The current cluster's timecode.
    cluster: u64,
    ready: VecDeque<Vec<u8>>,
    /// After a seek: frames of blocks before this time (ms) are dropped.
    skip_before: Option<u64>,
}

impl<R: Read> Webm<R> {
    pub(crate) fn new(r: R) -> Self {
        Self::resume(
            r,
            0,
            Facts {
                scale_ns: 1_000_000,
                ..Facts::default()
            },
            None,
        )
    }

    /// Reads from absolute offset `at` (a cluster), with what is known of the file.
    pub(crate) fn resume(r: R, at: u64, facts: Facts, skip_before: Option<u64>) -> Self {
        Self {
            r: Counting::new(r, at),
            facts,
            cluster: 0,
            ready: VecDeque::new(),
            skip_before,
        }
    }

    fn ms(&self, units: u64) -> u64 {
        units.saturating_mul(self.facts.scale_ns) / 1_000_000
    }

    /// The next Opus frame, or `None` at the end.
    pub(crate) fn next_packet(&mut self) -> io::Result<Option<Vec<u8>>> {
        loop {
            if let Some(p) = self.ready.pop_front() {
                return Ok(Some(p));
            }
            let Some(h) = Header::read(&mut self.r)? else {
                return Ok(None);
            };
            self.element(h)?;
        }
    }

    fn element(&mut self, h: Header) -> io::Result<()> {
        match h.id {
            SEGMENT => {
                self.facts.segment.get_or_insert(self.r.at());
            }
            CLUSTER | BLOCK_GROUP => {}
            TIMECODE => self.cluster = uint(&read_body(&mut self.r, h.size, 8)?),
            SIMPLE_BLOCK | BLOCK => self.block(h.size)?,
            INFO => {
                let body = read_body(&mut self.r, h.size, HEAD_MAX)?;
                super::ebml::info(&body, &mut self.facts);
            }
            TRACKS => {
                let body = read_body(&mut self.r, h.size, HEAD_MAX)?;
                self.facts.track = super::ebml::opus_track(&body);
                if self.facts.track.is_none() {
                    return Err(bad("no Opus track in the WebM file"));
                }
            }
            SEEK_HEAD => {
                let body = read_body(&mut self.r, h.size, HEAD_MAX)?;
                if let (Some(pos), Some(seg)) =
                    (super::ebml::cues_position(&body), self.facts.segment)
                {
                    self.facts.cues_at = Some(seg.saturating_add(pos));
                }
            }
            CUES => {
                let body = read_body(&mut self.r, h.size, CUES_MAX)?;
                self.facts.cues = super::ebml::cues(&body, &self.facts);
            }
            // An unknown-size element we do not know is read into.
            _ => {
                if let Some(n) = h.size {
                    skip(&mut self.r, n)?;
                }
            }
        }
        Ok(())
    }

    /// A block: frames of the Opus track are kept, others skipped unread.
    fn block(&mut self, size: Option<u64>) -> io::Result<()> {
        let size = size.ok_or_else(|| bad("a WebM block of unknown size"))?;
        let (track, len) = super::ebml::read_vint(&mut self.r)?;
        let rest = size
            .checked_sub(len)
            .ok_or_else(|| bad("a WebM block shorter than its header"))?;
        if Some(vint_value(track, len)) != self.facts.track {
            return skip(&mut self.r, rest);
        }
        let body = read_body(&mut self.r, Some(rest), BLOCK_MAX)?;
        let [t0, t1, flags, laced @ ..] = body.as_slice() else {
            return Err(bad("a WebM block shorter than its header"));
        };
        let rel = i64::from(i16::from_be_bytes([*t0, *t1]));
        let units = i64::try_from(self.cluster)
            .unwrap_or(i64::MAX)
            .saturating_add(rel);
        let at = self.ms(u64::try_from(units).unwrap_or(0));
        let frames = super::ebml::frames(*flags, laced)?;
        if self.skip_before.is_some_and(|t| at < t) {
            return Ok(());
        }
        self.skip_before = None;
        self.ready.extend(frames);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(id: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.push(0x01);
        out.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
        out.extend_from_slice(body);
        out
    }

    /// An element of unknown size (live WebM).
    fn open(id: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.push(0xff);
        out.extend_from_slice(body);
        out
    }

    fn block(track: u8, rel: i16, flags: u8, payload: &[u8]) -> Vec<u8> {
        let mut b = vec![0x80 | track];
        b.extend_from_slice(&rel.to_be_bytes());
        b.push(flags);
        b.extend_from_slice(payload);
        el(&[0xA3], &b)
    }

    fn file() -> Vec<u8> {
        let mut out = el(&[0x1A, 0x45, 0xDF, 0xA3], &el(&[0x42, 0x82], b"webm"));
        let mut info = el(&[0x2A, 0xD7, 0xB1], &[0x0F, 0x42, 0x40]);
        info.extend(el(&[0x44, 0x89], &300.0f64.to_be_bytes()));
        let mut video = el(&[0xD7], &[2]);
        video.extend(el(&[0x86], b"V_VP9"));
        let mut audio = el(&[0xD7], &[1]);
        audio.extend(el(&[0x86], b"A_OPUS"));
        let mut tracks = el(&[0xAE], &video);
        tracks.extend(el(&[0xAE], &audio));
        let mut seg = el(&[0x15, 0x49, 0xA9, 0x66], &info);
        seg.extend(el(&[0x16, 0x54, 0xAE, 0x6B], &tracks));
        let mut cluster = el(&[0xE7], &[0]);
        cluster.extend(block(1, 0, 0x80, &[0xfc, 0]));
        cluster.extend(block(2, 0, 0x80, &vec![7u8; 100_000]));
        // Xiph lacing: two frames of 2 and 3 bytes.
        cluster.extend(block(1, 20, 0x82, &[1, 2, 0xfc, 1, 0xfc, 2, 2]));
        // EBML lacing: three frames of 2, 3 (+1) and the rest.
        cluster.extend(block(
            1,
            60,
            0x86,
            &[2, 0x82, 0xC0, 0xfc, 3, 0xfc, 4, 4, 0xfc, 5],
        ));
        seg.extend(open(&[0x1F, 0x43, 0xB6, 0x75], &cluster));
        let mut second = el(&[0xE7], &[100]);
        second.extend(block(1, 0, 0x80, &[0xfc, 6]));
        seg.extend(open(&[0x1F, 0x43, 0xB6, 0x75], &second));
        out.extend(open(&[0x18, 0x53, 0x80, 0x67], &seg));
        out
    }

    fn all(bytes: &[u8]) -> io::Result<(Vec<Vec<u8>>, Option<u64>)> {
        let mut w = Webm::new(bytes);
        let mut out = Vec::new();
        while let Some(p) = w.next_packet()? {
            out.push(p);
        }
        Ok((out, w.facts.duration_ms))
    }

    #[test]
    fn opus_frames_come_out_of_every_lacing_and_video_is_skipped() {
        let (frames, duration) = all(&file()).unwrap();
        assert_eq!(
            frames,
            [
                vec![0xfc, 0],
                vec![0xfc, 1],
                vec![0xfc, 2, 2],
                vec![0xfc, 3],
                vec![0xfc, 4, 4],
                vec![0xfc, 5],
                vec![0xfc, 6],
            ]
        );
        assert_eq!(duration, Some(300));
    }

    #[test]
    fn damaged_files_fail_cleanly() {
        let good = file();
        // Every single-byte change, and every truncation, either reads or errs: no panic,
        // no huge allocation.
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0xff;
            let _ = all(&bad);
            let _ = all(&good[..i]);
        }
        // A declared size far beyond the cap is refused, not allocated.
        let mut huge = el(&[0x1A, 0x45, 0xDF, 0xA3], &[]);
        huge.extend([
            0x15, 0x49, 0xA9, 0x66, 0x01, 0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        ]);
        assert!(all(&huge).is_err());
    }
}
