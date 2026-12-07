//! Bots built against `zaun:bot@0.3.0` (wit/0.3.0/). 0.4.0 only adds `review-item`,
//! `verdict` and the `on-review` export, so every 0.3.0 import is the 0.4.0 implementation
//! under its `@0.3.0` name, with the same types, and a 0.3.0 bot has every export but
//! `on-review` (it cannot hold the `review` capability, §8.13 "Review").

mod exports;
mod imports;

pub(crate) use exports::Exports;
pub(crate) use imports::add_to_linker;
