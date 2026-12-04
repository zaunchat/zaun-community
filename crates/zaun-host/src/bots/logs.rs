//! The latest log lines of every hosted bot, for `zaun-host bot logs` (kept in memory only;
//! the host log has them too at `debug`).

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, PoisonError};

/// Lines kept per bot.
const KEEP: usize = 1_000;
/// Lines one answer carries.
const PAGE: usize = 500;

/// Numbered lines per bot (base64url id).
type Lines = HashMap<String, VecDeque<(u64, String)>>;

/// Every bot's recent lines, numbered in one sequence.
#[derive(Debug, Default)]
pub struct BotLogs {
    inner: Mutex<(u64, Lines)>,
}

impl BotLogs {
    /// Adds a line for `bot` (base64url id).
    pub(crate) fn push(&self, bot: &str, line: String) {
        let mut g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        g.0 += 1;
        let seq = g.0;
        let lines = g.1.entry(bot.to_owned()).or_default();
        if lines.len() == KEEP {
            lines.pop_front();
        }
        lines.push_back((seq, line));
    }

    /// `bot`'s lines after `after`, and the number to ask after next time.
    #[must_use]
    pub fn after(&self, bot: &str, after: Option<u64>) -> (Vec<String>, u64) {
        let g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let from = after.unwrap_or(0);
        let lines: Vec<&(u64, String)> =
            g.1.get(bot)
                .into_iter()
                .flatten()
                .filter(|(seq, _)| *seq > from)
                .take(PAGE)
                .collect();
        let next = lines.last().map_or(from, |(seq, _)| *seq);
        (lines.into_iter().map(|(_, l)| l.clone()).collect(), next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_page_by_sequence_and_old_ones_go() {
        let logs = BotLogs::default();
        for i in 0..KEEP + 5 {
            logs.push("a", format!("a{i}"));
        }
        logs.push("b", "b0".into());
        let (lines, next) = logs.after("a", None);
        assert_eq!(lines.len(), PAGE);
        assert_eq!(lines[0], "a5");
        let (rest, last) = logs.after("a", Some(next));
        assert_eq!(rest.len(), KEEP - PAGE);
        assert_eq!(rest.last().map(String::as_str), Some("a1004"));
        assert_eq!(logs.after("a", Some(last)), (Vec::new(), last));
        assert_eq!(logs.after("b", None).0, ["b0"]);
    }
}
