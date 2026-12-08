//! Bots built against `zaun:bot@0.3.0` (wit/0.3.0/). 0.4.0 only added `review-item`,
//! `verdict` and the `on-review` export, so a 0.3.0 bot is linked like a 0.4.0 one
//! (`crate::v4`): the same imports under their `@0.3.0` names, and every export but
//! `on-review` (it cannot hold the `review` capability, §8.13 "Review").

mod imports;

pub(crate) use imports::{add_to_linker, imports_at};
