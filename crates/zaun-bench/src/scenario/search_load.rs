//! A large searchable history written straight into `host.db` (the protocol path would take
//! hours for a million messages): synthetic text with a Zipf-like vocabulary, a few marker
//! words of known frequency, and links in some messages. The index's triggers run as for any
//! insert, so the load also times indexing.

use crate::prelude::*;

use zaun_community_engine::db::{DbError, Writer};
use zaun_community_protocol::ids::MessageId;

/// Rows per transaction.
const BATCH: usize = 10_000;
/// Distinct ordinary words.
const VOCABULARY: u64 = 20_000;
/// Simulated time between two loaded messages, ms (all of them end before "now").
const GAP_MS: u64 = 50;

/// In one message in ten.
pub const COMMON: &str = "zcommon";
/// In one message in ten thousand.
pub const RARE: &str = "zrare";

/// A xorshift64 generator: deterministic, no dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// Uniform in `[0, 1)`.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Ordinary word number `rank`: syllables, so words share prefixes as real ones do.
fn word(rank: u64) -> String {
    const SYL: [&str; 16] = [
        "ka", "lo", "mi", "ne", "ru", "sa", "te", "vo", "ba", "di", "fo", "ga", "hu", "ji", "pe",
        "ty",
    ];
    let mut r = rank;
    let mut w = String::new();
    loop {
        w.push_str(SYL[(r % 16) as usize]);
        r /= 16;
        if r == 0 {
            return w;
        }
    }
}

/// Message `i`'s text: 5–20 words, ranks log-uniform (Zipf-like), plus the markers.
fn text(rng: &mut Rng, i: usize) -> String {
    let n = 5 + rng.next() % 16;
    let mut words: Vec<String> = (0..n)
        .map(|_| word((VOCABULARY as f64).powf(rng.unit()) as u64))
        .collect();
    if i % 10 == 3 {
        words.push(COMMON.to_owned());
    }
    if i % 10_000 == 7 {
        words.push(RARE.to_owned());
    }
    if i % 50 == 11 {
        words.push(format!("https://example.org/page/{i}"));
    }
    words.join(" ")
}

/// Loads `n` messages into the community's `general` channel from `authors` at random, ending
/// just before the simulated now; returns the nanoseconds the inserts took (indexing included).
///
/// # Errors
/// SQLite or engine errors.
pub fn load(
    sim: &Sim,
    authors: &[zaun_community_protocol::ids::MemberId],
    n: usize,
) -> Result<u64> {
    let (Some(c), Some(ch)) = (sim.community, sim.general) else {
        return Err("no community".into());
    };
    let mut side = Writer::open(&sim.db_path)?;
    let start_ms = sim.now().saturating_sub(n as u64 * GAP_MS + 1);
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut ns = 0;
    for first in (0..n).step_by(BATCH) {
        let rows: Vec<(MessageId, String, usize)> = (first..n.min(first + BATCH))
            .map(|i| {
                let author = (rng.next() % authors.len() as u64) as usize;
                Ok((MessageId::random()?, text(&mut rng, i), author))
            })
            .collect::<Result<_>>()?;
        let sw = Stopwatch::start();
        side.transaction(|tx| -> std::result::Result<(), DbError> {
            let head: i64 = tx.query_row(
                "SELECT next_seq FROM channel_counters WHERE community_id = ?1 AND channel_id = ?2",
                (c.as_bytes(), ch.as_bytes()),
                |r| r.get(0),
            )?;
            let mut insert = tx.prepare_cached(
                "INSERT INTO messages (community_id, channel_id, message_id, created_seq, \
                 author_member_id, content, policy_rev, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, \
                 (SELECT history_policy_rev FROM channels WHERE community_id = ?1 AND channel_id = ?2), ?7)",
            )?;
            for (k, (id, body, author)) in rows.iter().enumerate() {
                let i = first + k;
                let at = start_ms + i as u64 * GAP_MS;
                let author = authors[*author];
                insert.execute((
                    c.as_bytes(),
                    ch.as_bytes(),
                    id.as_bytes(),
                    head + k as i64,
                    author.as_bytes(),
                    body,
                    at as i64,
                ))?;
            }
            tx.execute(
                "UPDATE channel_counters SET next_seq = next_seq + ?3 \
                 WHERE community_id = ?1 AND channel_id = ?2",
                (c.as_bytes(), ch.as_bytes(), rows.len() as i64),
            )?;
            Ok(())
        })?;
        ns += sw.ns();
    }
    Ok(ns)
}
