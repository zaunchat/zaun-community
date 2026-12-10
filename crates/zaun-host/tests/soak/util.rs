//! Small shared pieces: the seeded generator, time, and logging to the run's log.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub use crate::e2e::now_ms;

/// A seeded generator (splitmix64): the same seed gives the same workload and chaos schedule.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9e37_79b9_7f4a_7c15)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n` (`n` > 0).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }

    /// Uniform in `lo..=hi`.
    pub fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next_u64() % (hi - lo + 1)
    }

    /// True with probability `p`.
    pub fn chance(&mut self, p: f64) -> bool {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64 <= p
    }

    /// One of `items`.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    /// An index drawn by `weights`.
    pub fn weighted(&mut self, weights: &[u32]) -> usize {
        let total: u32 = weights.iter().sum();
        let mut at = self.below(total as usize) as u32;
        for (i, w) in weights.iter().enumerate() {
            if at < *w {
                return i;
            }
            at -= w;
        }
        weights.len() - 1
    }

    /// A generator of its own, so one part of the run does not shift another's draws.
    pub fn fork(&mut self) -> Self {
        Self::new(self.next_u64())
    }
}

/// The run's log (`soak.log` in the output directory), also printed.
pub struct Log {
    file: Mutex<std::fs::File>,
    start: u64,
}

impl Log {
    pub fn new(path: &Path) -> Self {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        Self {
            file: Mutex::new(file),
            start: now_ms(),
        }
    }

    /// Seconds since the run started.
    pub fn t(&self) -> f64 {
        (now_ms() - self.start) as f64 / 1000.0
    }

    pub fn line(&self, text: impl AsRef<str>) {
        let line = format!("[soak {:8.1}s] {}", self.t(), text.as_ref());
        eprintln!("{line}");
        let mut f = self.file.lock().unwrap();
        let _ = writeln!(f, "{line}");
    }
}

/// `dir/name`, created.
pub fn subdir(dir: &Path, name: &str) -> PathBuf {
    let d = dir.join(name);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Sleeps `ms` (the soak's loops poll; this is for the rare plain wait).
pub fn sleep_ms(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
}

/// The value at quantile `q` (0..=1) of `v` (sorted in place), or 0.
pub fn quantile(v: &mut [u64], q: f64) -> u64 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    let i = ((v.len() - 1) as f64 * q).round() as usize;
    v[i.min(v.len() - 1)]
}
