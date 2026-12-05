//! A hosted bot's queue (zaun:bot 0.2.0 queue control): the worker owns it as re-openable
//! entries, so tracks can be removed, moved, shuffled and looped; the player only plays the
//! one it is handed. Sans-IO: the worker turns [`Next`] into player calls.

use std::collections::VecDeque;
use std::sync::Arc;

use zaun_bot_runtime::LoopMode;
use zaun_voice::TrackEndReason;

/// Tracks a bot may queue.
pub(super) const QUEUE_MAX: usize = 100;

/// Where an entry's audio comes from; everything but a pushed stream can be opened again.
#[derive(Debug, Clone)]
pub(super) enum Src {
    Url(String),
    Ogg(Arc<Vec<u8>>),
    Stream,
}

/// A track to play, kept so it can be played again.
#[derive(Debug, Clone)]
pub(super) struct Entry {
    pub(super) src: Src,
    pub(super) title: Option<String>,
}

impl Entry {
    fn replayable(&self) -> bool {
        !matches!(self.src, Src::Stream)
    }

    /// The bytes an Ogg track holds; 0 for the others.
    pub(super) fn ogg_len(&self) -> usize {
        match &self.src {
            Src::Ogg(b) => b.len(),
            _ => 0,
        }
    }
}

/// What the player does after a track ended.
#[derive(Debug)]
pub(super) enum Next {
    /// Play this.
    Play(Entry),
    /// Nothing left: idle. `queue_ended` when the bot is told (`queue-ended`).
    Idle { queue_ended: bool },
}

/// The queue, the playing entry (with its player resource id) and the loop mode.
#[derive(Debug, Default)]
pub(super) struct Queue {
    items: VecDeque<Entry>,
    pub(super) current: Option<(u64, Entry)>,
    pub(super) mode: LoopMode,
}

impl Queue {
    /// Queues `e`; the queue's length, or `None` when full.
    pub(super) fn push(&mut self, e: Entry) -> Option<u32> {
        if self.items.len() >= QUEUE_MAX {
            return None;
        }
        self.items.push_back(e);
        u32::try_from(self.items.len()).ok()
    }

    /// The next entry, taken off the queue.
    pub(super) fn next(&mut self) -> Option<Entry> {
        self.items.pop_front()
    }

    pub(super) fn remove(&mut self, index: u32) -> Option<Entry> {
        self.items.remove(usize::try_from(index).ok()?)
    }

    /// Moves `from` to `to` (clamped to the end); `false` when `from` is past the end.
    pub(super) fn move_to(&mut self, from: u32, to: u32) -> bool {
        let Some(e) = usize::try_from(from)
            .ok()
            .and_then(|i| self.items.remove(i))
        else {
            return false;
        };
        let to = usize::try_from(to)
            .unwrap_or(usize::MAX)
            .min(self.items.len());
        self.items.insert(to, e);
        true
    }

    /// Fisher-Yates with `below(n)`, a uniform number in `0..n`.
    pub(super) fn shuffle(&mut self, mut below: impl FnMut(usize) -> usize) {
        let items = self.items.make_contiguous();
        for i in (1..items.len()).rev() {
            items.swap(i, below(i + 1).min(i));
        }
    }

    pub(super) fn clear(&mut self) {
        self.items.clear();
    }

    /// Bytes of the Ogg tracks queued and playing.
    pub(super) fn ogg_bytes(&self) -> usize {
        self.items
            .iter()
            .chain(self.current.as_ref().map(|(_, e)| e))
            .map(Entry::ogg_len)
            .sum()
    }

    pub(super) fn titles(&self) -> Vec<Option<String>> {
        self.items.iter().map(|e| e.title.clone()).collect()
    }

    /// Track `id` ended for `reason`; `None` when it is not the current one (replaced or
    /// stopped already). Loop rules: `track` replays a track that played out, `queue` puts a
    /// played-out or skipped track at the end (its own freed place, so a full queue never
    /// refuses it); a failed track is never looped.
    pub(super) fn ended(&mut self, id: u64, reason: TrackEndReason) -> Option<Next> {
        if self.current.as_ref().is_none_or(|(c, _)| *c != id) {
            return None;
        }
        let (_, entry) = self.current.take()?;
        let looping = entry.replayable() && reason != TrackEndReason::Failed;
        if looping && self.mode == LoopMode::Track && reason == TrackEndReason::Finished {
            return Some(Next::Play(entry));
        }
        if looping && self.mode == LoopMode::Queue {
            self.items.push_back(entry);
        }
        Some(match self.items.pop_front() {
            Some(e) => Next::Play(e),
            None => Next::Idle {
                queue_ended: reason != TrackEndReason::Stopped,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(t: &str) -> Entry {
        Entry {
            src: Src::Url(format!("https://x/{t}")),
            title: Some(t.to_owned()),
        }
    }

    fn titles(q: &Queue) -> Vec<String> {
        q.titles()
            .into_iter()
            .map(Option::unwrap_or_default)
            .collect()
    }

    fn played(n: Option<Next>) -> String {
        match n {
            Some(Next::Play(e)) => e.title.unwrap_or_default(),
            Some(Next::Idle { queue_ended }) => format!("idle:{queue_ended}"),
            None => "stale".to_owned(),
        }
    }

    #[test]
    fn remove_move_shuffle_and_clear() {
        let mut q = Queue::default();
        for t in ["a", "b", "c", "d"] {
            q.push(e(t));
        }
        assert_eq!(q.remove(1).and_then(|e| e.title).as_deref(), Some("b"));
        assert!(q.remove(9).is_none());
        assert!(q.move_to(0, 99));
        assert_eq!(titles(&q), ["c", "d", "a"]);
        assert!(q.move_to(2, 0));
        assert_eq!(titles(&q), ["a", "c", "d"]);
        assert!(!q.move_to(3, 0));
        q.shuffle(|_| 0);
        assert_eq!(titles(&q), ["c", "d", "a"]);
        q.clear();
        assert!(q.titles().is_empty());
        for i in 0..QUEUE_MAX {
            assert!(q.push(e(&i.to_string())).is_some());
        }
        assert!(q.push(e("x")).is_none());
    }

    #[test]
    fn loop_rules() {
        use TrackEndReason as R;
        let mut q = Queue::default();
        q.push(e("b"));
        q.current = Some((1, e("a")));
        // A stale id (the track was replaced) changes nothing.
        assert_eq!(played(q.ended(9, R::Finished)), "stale");
        // Off: go on, then idle with queue-ended.
        assert_eq!(played(q.ended(1, R::Finished)), "b");
        q.current = Some((2, e("b")));
        assert_eq!(played(q.ended(2, R::Skipped)), "idle:true");
        // Track: a played-out track plays again; a skipped or failed one goes on.
        q.mode = LoopMode::Track;
        q.current = Some((3, e("a")));
        assert_eq!(played(q.ended(3, R::Finished)), "a");
        q.push(e("c"));
        q.current = Some((4, e("a")));
        assert_eq!(played(q.ended(4, R::Skipped)), "c");
        // Queue: played-out and skipped tracks go to the end; failed ones are dropped.
        q.mode = LoopMode::Queue;
        q.current = Some((5, e("c")));
        assert_eq!(played(q.ended(5, R::Finished)), "c");
        q.push(e("d"));
        q.current = Some((6, e("c")));
        assert_eq!(played(q.ended(6, R::Skipped)), "d");
        assert_eq!(titles(&q), ["c"]);
        q.current = Some((7, e("d")));
        assert_eq!(played(q.ended(7, R::Failed)), "c");
        assert!(q.titles().is_empty());
        // A full queue still takes the looped track back.
        for i in 0..QUEUE_MAX {
            q.push(e(&i.to_string()));
        }
        q.current = Some((8, e("z")));
        assert_eq!(played(q.ended(8, R::Finished)), "0");
        assert_eq!(q.titles().len(), QUEUE_MAX);
        // A pushed stream is never looped.
        q.clear();
        q.current = Some((
            10,
            Entry {
                src: Src::Stream,
                title: None,
            },
        ));
        assert_eq!(played(q.ended(10, R::Finished)), "idle:true");
    }
}
