//! Helpers for a community owner, the holder of the root key (§4, ADR-0005, ADR-0011): the
//! genesis descriptor and host delegation, `community.create`, root rotation and recovery
//! with the pre-committed recovery key, descriptor revisions and export approvals. The root
//! and recovery keys never leave the owner's devices; only signed objects do.

mod approve;
mod content;
mod create;
mod genesis;
mod host;
mod keys;
mod revise;
mod rotate;

pub use approve::approve_export;
pub use content::DescriptorContent;
pub use create::create_body;
pub use genesis::Genesis;
pub use genesis::delegate;
pub use genesis::genesis;
pub use host::HostInfo;
pub use keys::{generate_recovery_key, generate_root_key};
pub use revise::next_revision;
pub use revise::publish_body;
pub use revise::resign_delegation;
pub use rotate::Rotated;
pub use rotate::rotate_root;
pub use rotate::rotated_revision;
