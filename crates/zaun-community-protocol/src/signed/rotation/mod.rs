//! `RootRotation` and `SignedRootRotation` (specification §4.6, ctx `zaun/v1/root-rotation`).
//!
//! Pre-rotation (KERI style): every root key commits to the next one with
//! `next_root_hash(k)`; the genesis commitment is part of the `CommunityId`. A rotation
//! reveals the committed key, is signed by it **alone**, and carries the next commitment. A
//! thief holding only the current root key therefore cannot rotate, and the owner recovers by
//! rotating with the pre-committed (recovery) key.

mod chain;
mod head;
mod link;
mod root_rotation;

pub use chain::{claimed_genesis, verify_chain};
pub use head::ChainHead;
pub use link::SignedRootRotation;
pub use root_rotation::RootRotation;
