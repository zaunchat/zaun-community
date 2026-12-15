//! The `communities` table: one row per hosted community.

pub(crate) mod admin;
pub mod pictures;
mod table;

pub use table::{
    CommunityRecord, CommunityState, StateOwner, StoredDelegation, delegations, expires_column,
    get, insert, insert_delegation, insert_history, owner, state_owner,
};
