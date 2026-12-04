//! A track read from a file the application can open at any offset ([`RangeSource`]): the
//! host's HTTP fetch with byte ranges, or bytes in memory. The format is told from the first
//! bytes, not the name or the content type; the track knows its length when the file says,
//! and seeks when the source takes ranges.

use std::io::{self, BufRead, BufReader, Read};

use super::ogg::OggOpus;
use super::ogg_seek::{last_granule, seek_point};
use super::webm::{Webm, read_cues};

/// Samples per millisecond (Opus in WebRTC is 48 kHz).
const PER_MS: u64 = 48;

/// A file read from any offset.
pub trait RangeSource: Send {
    /// The bytes from `offset` to the end. Offset 0 comes first; others only when
    /// [`seekable`](Self::seekable).
    ///
    /// # Errors
    /// The transport's failure.
    fn open_at(&mut self, offset: u64) -> io::Result<Box<dyn Read + Send>>;
    /// The file's length, when known (after offset 0 was opened).
    fn size(&self) -> Option<u64>;
    /// Whether offsets other than 0 can be opened (after offset 0 was opened).
    fn seekable(&self) -> bool;
}

/// Why a seek did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeekError {
    /// Nothing is playing.
    NothingPlays,
    /// This track cannot seek: a live stream, pushed packets, or a server without ranges.
    Unsupported,
    /// Reading the file failed; names no URL.
    Failed(String),
}

type Reader = BufReader<Box<dyn Read + Send>>;

enum Format {
    Ogg(OggOpus<Reader>),
    Webm(Webm<Reader>),
}

/// Opus packets out of a [`RangeSource`].
pub(crate) struct FileTrack {
    src: Box<dyn RangeSource>,
    format: Option<Format>,
    duration_ms: Option<u64>,
    /// The length was looked for (once).
    probed: bool,
    /// A seek went past the end: the track is over.
    over: bool,
}

/// Ogg's capture pattern and EBML's magic (WebM).
const OGG: &[u8] = b"OggS";
const EBML: &[u8] = &[0x1a, 0x45, 0xdf, 0xa3];

impl FileTrack {
    pub(crate) fn new(src: Box<dyn RangeSource>) -> Self {
        Self {
            src,
            format: None,
            duration_ms: None,
            probed: false,
            over: false,
        }
    }

    pub(crate) const fn duration_ms(&self) -> Option<u64> {
        self.duration_ms
    }

    /// Opens the file and tells its format.
    fn open(&mut self) -> io::Result<()> {
        let mut r = BufReader::with_capacity(64 << 10, self.src.open_at(0)?);
        let head = r.fill_buf()?;
        if head.starts_with(OGG) {
            self.format = Some(Format::Ogg(OggOpus::new(r)));
            Ok(())
        } else if head.starts_with(EBML) {
            self.format = Some(Format::Webm(Webm::new(r)));
            Ok(())
        } else {
            Err(io::Error::other("unsupported audio format"))
        }
    }

    /// The length, from the last page, once the stream's head was read.
    fn probe_ogg(&mut self, serial: u32, pre_skip: u64) {
        let (Some(size), true) = (self.src.size(), self.src.seekable()) else {
            return;
        };
        if let Ok(Some(g)) = last_granule(self.src.as_mut(), size, serial) {
            self.duration_ms = Some(g.saturating_sub(pre_skip) / PER_MS);
        }
    }

    pub(crate) fn next_packet(&mut self) -> io::Result<Option<Vec<u8>>> {
        if self.over {
            return Ok(None);
        }
        if self.format.is_none() {
            self.open()?;
        }
        let (packet, head) = match &mut self.format {
            Some(Format::Ogg(o)) => {
                let packet = o.next_packet()?;
                (packet, o.serial().map(|s| (s, o.pre_skip())))
            }
            Some(Format::Webm(w)) => {
                let packet = w.next_packet()?;
                // The length is in Info, read before the first frame.
                if self.duration_ms.is_none() {
                    self.duration_ms = w.facts.duration_ms;
                }
                self.probed = true;
                (packet, None)
            }
            None => return Ok(None),
        };
        // Once, before the first packet is sent: no gap mid-track.
        if !self.probed
            && packet.is_some()
            && let Some((serial, pre_skip)) = head
        {
            self.probed = true;
            self.probe_ogg(serial, pre_skip);
        }
        Ok(packet)
    }

    /// A WebM seek: through `Cues` (read where the SeekHead says when the file has them at
    /// its end), to the last cue at or before `ms`; frames before `ms` are then dropped.
    fn seek_webm(&mut self, ms: u64, duration: u64) -> Result<u64, SeekError> {
        let failed = |e: io::Error| SeekError::Failed(e.to_string());
        let Some(Format::Webm(w)) = &self.format else {
            return Err(SeekError::Unsupported);
        };
        let mut facts = w.facts.clone();
        if ms >= duration {
            self.over = true;
            return Ok(duration);
        }
        if facts.cues.is_empty()
            && let Some(at) = facts.cues_at
        {
            let mut r = self.src.open_at(at).map_err(failed)?;
            facts.cues = read_cues(&mut r, &facts).map_err(failed)?;
        }
        let Some(&(_, cluster)) = facts
            .cues
            .iter()
            .take_while(|(t, _)| *t <= ms)
            .last()
            .or_else(|| facts.cues.first())
        else {
            return Err(SeekError::Unsupported);
        };
        let r = BufReader::new(self.src.open_at(cluster).map_err(failed)?);
        self.format = Some(Format::Webm(Webm::resume(r, cluster, facts, Some(ms))));
        Ok(ms)
    }

    /// Moves to `ms`; returns where playback now is, ms.
    pub(crate) fn seek(&mut self, ms: u64) -> Result<u64, SeekError> {
        let failed = |e: io::Error| SeekError::Failed(e.to_string());
        let (Some(size), true, Some(duration)) =
            (self.src.size(), self.src.seekable(), self.duration_ms)
        else {
            return Err(SeekError::Unsupported);
        };
        let o = match &mut self.format {
            Some(Format::Ogg(o)) => o,
            Some(Format::Webm(_)) => return self.seek_webm(ms, duration),
            None => return Err(SeekError::Unsupported),
        };
        let (Some(serial), pre_skip) = (o.serial(), o.pre_skip()) else {
            return Err(SeekError::Unsupported);
        };
        if ms >= duration {
            self.over = true;
            return Ok(duration);
        }
        if ms == 0 {
            let r = BufReader::new(self.src.open_at(0).map_err(failed)?);
            self.format = Some(Format::Ogg(OggOpus::new(r)));
            return Ok(0);
        }
        let target = ms * PER_MS + pre_skip;
        match seek_point(self.src.as_mut(), size, serial, target).map_err(failed)? {
            None => {
                self.over = true;
                Ok(duration)
            }
            Some((offset, before)) => {
                let r = BufReader::new(self.src.open_at(offset).map_err(failed)?);
                self.format = Some(Format::Ogg(OggOpus::resume(r, serial, pre_skip)));
                Ok(before.saturating_sub(pre_skip) / PER_MS)
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::ogg::crc32;
    use crate::ogg::tests::{head, page};

    /// Bytes in memory, opened at any offset.
    pub(crate) struct Mem(pub(crate) Vec<u8>, pub(crate) bool);

    impl RangeSource for Mem {
        fn open_at(&mut self, offset: u64) -> io::Result<Box<dyn Read + Send>> {
            let at = usize::try_from(offset).unwrap().min(self.0.len());
            Ok(Box::new(Cursor::new(self.0[at..].to_vec())))
        }
        fn size(&self) -> Option<u64> {
            Some(self.0.len() as u64)
        }
        fn seekable(&self) -> bool {
            self.1
        }
    }

    /// `page` with a granule position.
    fn with_granule(mut p: Vec<u8>, granule: u64) -> Vec<u8> {
        p[6..14].copy_from_slice(&granule.to_le_bytes());
        p[22..26].fill(0);
        let crc = crc32(&p);
        p[22..26].copy_from_slice(&crc.to_le_bytes());
        p
    }

    /// `pages` pages of five 20 ms packets each; packet n says `n` (two bytes).
    pub(crate) fn file(pages: u16) -> Vec<u8> {
        let mut out = page(5, 0, 0x02, &[&head()], false);
        out.extend(page(5, 1, 0, &[b"OpusTags\0\0\0\0\0\0\0\0"], false));
        for p in 0..pages {
            let packets: Vec<Vec<u8>> = (0..5)
                .map(|k| {
                    let [a, b] = (p * 5 + k).to_be_bytes();
                    vec![0xfc, a, b]
                })
                .collect();
            let refs: Vec<&[u8]> = packets.iter().map(Vec::as_slice).collect();
            let kind = if p + 1 == pages { 0x04 } else { 0 };
            let granule = 312 + (u64::from(p) + 1) * 5 * 960;
            out.extend(with_granule(
                page(5, u32::from(p) + 2, kind, &refs, false),
                granule,
            ));
        }
        out
    }

    fn number(p: &[u8]) -> u16 {
        u16::from_be_bytes([p[1], p[2]])
    }

    #[test]
    fn an_ogg_file_knows_its_length_and_seeks_by_pages() {
        // 2 000 pages of 100 ms: 200 s, several bisection windows long.
        let mut t = FileTrack::new(Box::new(Mem(file(2_000), true)));
        assert_eq!(number(&t.next_packet().unwrap().unwrap()), 0);
        assert_eq!(t.duration_ms(), Some(200_000));
        // 123.45 s is in page 1234 (packets 6170-6174); playback restarts at its start.
        assert_eq!(t.seek(123_450), Ok(123_400));
        assert_eq!(number(&t.next_packet().unwrap().unwrap()), 6_170);
        assert_eq!(number(&t.next_packet().unwrap().unwrap()), 6_171);
        // Back to the start, then past the end: the track is over.
        assert_eq!(t.seek(0), Ok(0));
        assert_eq!(number(&t.next_packet().unwrap().unwrap()), 0);
        assert_eq!(t.seek(500_000), Ok(200_000));
        assert_eq!(t.next_packet().unwrap(), None);
        // A time on a page boundary starts at that page.
        let mut t = FileTrack::new(Box::new(Mem(file(50), true)));
        t.next_packet().unwrap();
        assert_eq!(t.seek(3_000), Ok(3_000));
        assert_eq!(number(&t.next_packet().unwrap().unwrap()), 150);
    }

    #[test]
    fn without_ranges_or_a_known_format_there_is_no_seek() {
        let mut t = FileTrack::new(Box::new(Mem(file(3), false)));
        t.next_packet().unwrap();
        assert_eq!(t.duration_ms(), None);
        assert_eq!(t.seek(10), Err(SeekError::Unsupported));
        let mut t = FileTrack::new(Box::new(Mem(b"RIFF....WAVE".to_vec(), true)));
        let e = t.next_packet().unwrap_err();
        assert_eq!(e.to_string(), "unsupported audio format");
    }

    /// Packets left and their total length, ms.
    fn drain(t: &mut FileTrack) -> (usize, u64) {
        let (mut n, mut ms) = (0, 0);
        while let Some(p) = t.next_packet().unwrap() {
            n += 1;
            ms += u64::from(crate::ogg::packet_samples(&p).unwrap()) / PER_MS;
        }
        (n, ms)
    }

    /// Real files from ffmpeg in `ZAUN_VOICE_MEDIA`: a 37 s libopus sine as `tone.opus`,
    /// `tone.webm` (Cues at the end), `tone-cuesfront.webm` (`-cues_to_front 1`), and a 20 s
    /// `tone-live.webm` (`-live 1`: unknown sizes, no Cues). Skipped when unset.
    #[test]
    fn real_files_play_seek_and_know_their_length() {
        let Ok(dir) = std::env::var("ZAUN_VOICE_MEDIA") else {
            eprintln!("skipped: set ZAUN_VOICE_MEDIA");
            return;
        };
        for name in ["tone.opus", "tone.webm", "tone-cuesfront.webm"] {
            let bytes = std::fs::read(format!("{dir}/{name}")).unwrap();
            let mut t = FileTrack::new(Box::new(Mem(bytes.clone(), true)));
            let (_, total) = drain(&mut t);
            assert!((36_900..=37_100).contains(&total), "{name}: {total}");
            let d = t.duration_ms().unwrap();
            assert!((36_900..=37_100).contains(&d), "{name}: {d}");
            let mut t = FileTrack::new(Box::new(Mem(bytes, true)));
            t.next_packet().unwrap();
            let at = t.seek(20_000).unwrap();
            assert!((18_900..=20_000).contains(&at), "{name}: {at}");
            let (_, rest) = drain(&mut t);
            assert!(
                rest.abs_diff(total - at) <= 40,
                "{name}: {at} + {rest} vs {total}"
            );
        }
        let bytes = std::fs::read(format!("{dir}/tone-live.webm")).unwrap();
        let mut t = FileTrack::new(Box::new(Mem(bytes, true)));
        t.next_packet().unwrap();
        assert_eq!(t.seek(5_000), Err(SeekError::Unsupported));
        let (_, total) = drain(&mut t);
        assert!((19_900..=20_100).contains(&(total + 20)), "live: {total}");
    }
}
