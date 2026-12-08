//! AutoMod's matcher (specification §8.17): pure, no database. Rules compile once per
//! community and revision ([`cache`]); a message, name or status is folded once
//! ([`normalize`]) and scanned in time linear in its length ([`scan`]). The handlers and
//! actions are in `service/automod`.

pub(crate) mod cache;
pub(crate) mod compile;
pub(crate) mod normalize;
pub(crate) mod scan;

pub use cache::AutomodCache;

#[cfg(test)]
mod tests;
