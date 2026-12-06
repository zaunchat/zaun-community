//! `CommunityDescriptor` (specification §4.1, ctx `zaun/v1/descriptor`).

mod codec;
mod community_descriptor;
mod parts;
mod rules;

pub use community_descriptor::{CommunityDescriptor, claimed_embedded_rotation};
pub use parts::{AdmissionMode, AdmissionSummary, DelegationRef, Discovery, VerificationLevel};
