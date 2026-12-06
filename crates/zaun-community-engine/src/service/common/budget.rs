//! Byte budgets of paged responses (specification §12): a response stops adding items before
//! their JSON would exceed its budget, so it always fits one frame, and says that more follow
//! (`has_more`, `next`, `evidence_next`). The first item always goes (the limits make every
//! single item fit on its own), except in `sync.resume`, which continues with `sync.events`.

use serde::Serialize;

/// What is left of a response's budget.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Budget {
    left: usize,
    taken: bool,
}

impl Budget {
    /// `bytes` for the items; the first item always goes.
    pub(crate) const fn new(bytes: usize) -> Self {
        Self {
            left: bytes,
            taken: false,
        }
    }

    /// `bytes` for the items, the first included: nothing goes that does not fit.
    pub(crate) const fn strict(bytes: usize) -> Self {
        Self {
            left: bytes,
            taken: true,
        }
    }

    /// Takes an item of `size` bytes plus its separating comma when it fits, or when it is
    /// the first.
    pub(crate) fn take(&mut self, size: usize) -> bool {
        let size = size.saturating_add(1);
        if self.taken && size > self.left {
            return false;
        }
        self.left = self.left.saturating_sub(size);
        self.taken = true;
        true
    }
}

/// Keeps the leading `items` whose JSON (as `size` measures it) fits `bytes`, the first
/// always; whether any was cut. For the id-paged lists, whose `next` (or `has_more`) then
/// names where the rest continue.
pub(crate) fn fit<T>(items: &mut Vec<T>, bytes: usize, size: impl Fn(&T) -> usize) -> bool {
    let mut budget = Budget::new(bytes);
    let keep = items
        .iter()
        .position(|i| !budget.take(size(i)))
        .unwrap_or(items.len());
    let cut = keep < items.len();
    items.truncate(keep);
    cut
}

/// The JSON length of `value` (`usize::MAX` when it cannot be written, so it never fits).
pub(crate) fn json_len<T: Serialize + ?Sized>(value: &T) -> usize {
    serde_json::to_string(value).map_or(usize::MAX, |s| s.len())
}
