//! A bot's own audio stream (zaun:bot 0.2.0 `audio`, Opus): packets the bot writes play over
//! its music, which waits and goes on after. Writes take all their packets or none, buffered
//! time is the packets' real length, and `audio-low` asks for more once per write.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use zaun_voice::{AudioResource, OPUS_PACKET_MAX, packet_samples};

/// The most a stream buffers: 3 s.
const BUFFER_MS: u64 = 3_000;
/// Packets a stream holds at most (3 s of the shortest, 2.5 ms).
const PACKETS_MAX: usize = 1_200;
/// Samples per ms.
const PER_MS: u64 = 48;
/// 20 ms of Opus silence (RFC 6716 TOC 0xf8): sent while the buffer is dry.
const SILENCE: [u8; 3] = [0xf8, 0xff, 0xfe];

/// What the writer and the player thread share.
struct Shared {
    /// Samples written and not yet played.
    buffered: AtomicU64,
    /// `audio-low` below this many samples.
    low: u64,
    /// A write happened since the last `audio-low`.
    armed: AtomicBool,
    /// `close(false)`: stop now.
    closed: AtomicBool,
    /// `close(true)`: end once the buffer has played.
    draining: AtomicBool,
    low_notice: Box<dyn Fn(u32) + Send + Sync>,
}

impl Shared {
    fn ms(&self) -> u32 {
        u32::try_from(self.buffered.load(Ordering::Relaxed) / PER_MS).unwrap_or(u32::MAX)
    }
}

/// The player's side: packets as they come, silence while dry.
struct Feed {
    rx: Receiver<Vec<u8>>,
    shared: Arc<Shared>,
}

impl Iterator for Feed {
    type Item = Vec<u8>;

    fn next(&mut self) -> Option<Vec<u8>> {
        let s = &self.shared;
        if s.closed.load(Ordering::Relaxed) {
            return None;
        }
        let Ok(p) = self.rx.try_recv() else {
            // Dry: silence keeps the stream open, unless it was closed to drain.
            return (!s.draining.load(Ordering::Relaxed)).then(|| SILENCE.to_vec());
        };
        let samples = u64::from(packet_samples(&p).unwrap_or(960));
        let left = s.buffered.load(Ordering::Relaxed).saturating_sub(samples);
        s.buffered.store(left, Ordering::Relaxed);
        if left < s.low && s.armed.swap(false, Ordering::Relaxed) {
            (s.low_notice)(s.ms());
        }
        Some(p)
    }
}

/// The bot's side of an open stream.
pub(super) struct AudioStream {
    /// The player resource's id.
    pub(super) id: u64,
    tx: Option<Sender<Vec<u8>>>,
    rx: Receiver<Vec<u8>>,
    shared: Arc<Shared>,
}

/// An error code and, for `BUSY`, how long to wait.
pub(super) type Refusal = (&'static str, Option<u64>);

impl AudioStream {
    /// A stream and the resource that plays it; `low_ms` is the low-water mark.
    pub(super) fn open(
        low_ms: u32,
        title: Option<String>,
        low_notice: Box<dyn Fn(u32) + Send + Sync>,
    ) -> (Self, AudioResource) {
        let (tx, rx) = bounded(PACKETS_MAX);
        let shared = Arc::new(Shared {
            buffered: AtomicU64::new(0),
            low: u64::from(low_ms) * PER_MS,
            armed: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            draining: AtomicBool::new(false),
            low_notice,
        });
        let feed = Feed {
            rx: rx.clone(),
            shared: Arc::clone(&shared),
        };
        let r = AudioResource::opus_packets(feed);
        let r = match title {
            Some(t) => r.with_title(t),
            None => r,
        };
        let me = Self {
            id: r.id(),
            tx: Some(tx),
            rx,
            shared,
        };
        (me, r)
    }

    /// Queues every packet or none; the audio buffered after, ms.
    pub(super) fn write(&self, packets: Vec<Vec<u8>>) -> Result<u32, Refusal> {
        let mut total = 0u64;
        for p in &packets {
            let samples = packet_samples(p).filter(|_| p.len() <= OPUS_PACKET_MAX);
            total += u64::from(samples.ok_or(("BAD_REQUEST", None))?);
        }
        let tx = self.tx.as_ref().ok_or(("CONFLICT", None))?;
        let after = self.shared.buffered.load(Ordering::Relaxed) + total;
        let room = PACKETS_MAX.saturating_sub(tx.len());
        if after > BUFFER_MS * PER_MS || packets.len() > room {
            let wait = (after.saturating_sub(BUFFER_MS * PER_MS) / PER_MS).max(20);
            return Err(("BUSY", Some(wait)));
        }
        for p in packets {
            match tx.try_send(p) {
                Ok(()) => {}
                Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
                    return Err(("CONFLICT", None));
                }
            }
        }
        self.shared.buffered.fetch_add(total, Ordering::Relaxed);
        self.shared.armed.store(true, Ordering::Relaxed);
        Ok(self.shared.ms())
    }

    /// The audio written and not yet played, ms.
    pub(super) fn buffered_ms(&self) -> u32 {
        self.shared.ms()
    }

    /// Drops everything buffered; the stream stays open.
    pub(super) fn clear(&self) {
        while self.rx.try_recv().is_ok() {}
        self.shared.buffered.store(0, Ordering::Relaxed);
    }

    /// Ends the stream: after its buffer plays (`drain`), or at once.
    pub(super) fn close(&mut self, drain: bool) {
        if drain {
            self.shared.draining.store(true, Ordering::Relaxed);
        } else {
            self.shared.closed.store(true, Ordering::Relaxed);
        }
        self.tx = None;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn writes_take_all_or_nothing_and_low_water_asks_once_per_write() {
        let lows = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&lows);
        let (s, _r) =
            AudioStream::open(100, None, Box::new(move |ms| seen.lock().unwrap().push(ms)));
        let p20 = vec![0xfc, 1];
        let p60 = vec![0x18, 1];
        assert_eq!(s.write(vec![p20.clone(); 10]), Ok(200));
        assert_eq!(s.write(vec![p60.clone(); 10]), Ok(800));
        // 2.3 s more would pass 3 s: refused whole, nothing queued.
        assert_eq!(s.write(vec![p60.clone(); 40]), Err(("BUSY", Some(200))));
        assert_eq!(s.buffered_ms(), 800);
        assert_eq!(s.write(vec![vec![]]), Err(("BAD_REQUEST", None)));
        let mut feed = Feed {
            rx: s.rx.clone(),
            shared: Arc::clone(&s.shared),
        };
        for _ in 0..19 {
            feed.next().unwrap();
        }
        // Below 100 ms once: one audio-low, then none until the next write.
        assert_eq!(*lows.lock().unwrap(), [60]);
        assert_eq!(feed.next(), Some(p60.clone()));
        assert_eq!(feed.next(), Some(SILENCE.to_vec()));
        assert_eq!(lows.lock().unwrap().len(), 1);
        s.write(vec![p20.clone()]).unwrap();
        s.clear();
        assert_eq!(s.buffered_ms(), 0);
        assert_eq!(feed.next(), Some(SILENCE.to_vec()));
    }

    #[test]
    fn closing_drains_or_stops() {
        let (mut s, _r) = AudioStream::open(200, None, Box::new(|_| {}));
        s.write(vec![vec![0xfc, 1]; 2]).unwrap();
        let mut feed = Feed {
            rx: s.rx.clone(),
            shared: Arc::clone(&s.shared),
        };
        s.close(true);
        assert!(feed.next().is_some() && feed.next().is_some());
        assert_eq!(feed.next(), None);
        let (mut s, _r) = AudioStream::open(200, None, Box::new(|_| {}));
        s.write(vec![vec![0xfc, 1]; 2]).unwrap();
        s.close(false);
        assert_eq!(s.write(vec![vec![0xfc, 1]]), Err(("CONFLICT", None)));
        let mut feed = Feed {
            rx: s.rx.clone(),
            shared: Arc::clone(&s.shared),
        };
        assert_eq!(feed.next(), None);
    }
}
