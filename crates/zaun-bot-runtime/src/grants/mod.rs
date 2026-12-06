//! What a bot may do (specification §8.13): permission bits and capabilities. The effective
//! grants are the manifest's request ∩ the installer's choice ∩ the operator's ceiling.

mod rules;

#[cfg(test)]
mod tests;

pub use rules::{Capabilities, Grants, host_matches};
