//! `relevance` order of `message.search` (specification §8.5): BM25 over the content of the
//! member's newest readable matches, with every statistic (how many documents, how many hold
//! each term, their average length) taken from those matches alone.
//!
//! FTS5's own `bm25()` counts every row of the host-wide index: other communities, channels
//! the member cannot view, other people's DMs. Ranking by it would let hidden text change
//! the order a member sees (an oracle on what it cannot read). Ranking a bounded pool also
//! bounds the work.

use zaun_community_protocol::command::message::search_terms::{Term, words};

use crate::repo::messages::MessageRecord;

/// The newest readable matches ranked; relevance pages end there.
pub(super) const POOL: u32 = zaun_community_protocol::limits::SEARCH_RELEVANCE_POOL;
const K1: f64 = 1.2;
const B: f64 = 0.75;

fn float(n: usize) -> f64 {
    f64::from(u32::try_from(n).unwrap_or(u32::MAX))
}

/// `rows`, newest first, reordered best match first; newer first among equal scores.
#[must_use]
pub(super) fn rank(rows: Vec<(i64, MessageRecord)>, terms: &[Term]) -> Vec<(i64, MessageRecord)> {
    let docs: Vec<Vec<String>> = rows
        .iter()
        .map(|(_, m)| {
            let text = m.content.as_deref().unwrap_or("");
            words(text).into_iter().map(|w| w.2).collect()
        })
        .collect();
    let n = float(docs.len());
    let avg = (float(docs.iter().map(Vec::len).sum()) / n.max(1.0)).max(1.0);
    let tf: Vec<Vec<f64>> = docs
        .iter()
        .map(|d| terms.iter().map(|t| float(occurrences(d, t))).collect())
        .collect();
    let idf: Vec<f64> = (0..terms.len())
        .map(|k| {
            let df = float(tf.iter().filter(|f| f[k] > 0.0).count());
            ((n - df + 0.5) / (df + 0.5) + 1.0).ln()
        })
        .collect();
    let mut scored: Vec<(f64, usize)> = tf
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let norm = K1 * (1.0 - B + B * float(docs[i].len()) / avg);
            let s = f
                .iter()
                .zip(&idf)
                .map(|(f, w)| w * f * (K1 + 1.0) / (f + norm));
            (s.sum(), i)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut rows: Vec<Option<(i64, MessageRecord)>> = rows.into_iter().map(Some).collect();
    scored
        .into_iter()
        .filter_map(|(_, i)| rows.get_mut(i).and_then(Option::take))
        .collect()
}

/// How often `term` occurs in `doc`: its words adjacent and in order, the last a prefix when
/// the term is one.
fn occurrences(doc: &[String], term: &Term) -> usize {
    let n = term.words.len();
    (0..doc.len().saturating_sub(n.saturating_sub(1)))
        .filter(|&i| {
            doc[i..]
                .iter()
                .zip(&term.words)
                .enumerate()
                .all(|(k, (w, t))| {
                    if term.prefix && k + 1 == n {
                        w.starts_with(t.as_str())
                    } else {
                        w == t
                    }
                })
                && doc.len() >= i + n
        })
        .count()
}
