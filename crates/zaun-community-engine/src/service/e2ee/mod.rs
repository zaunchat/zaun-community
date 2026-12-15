//! Encrypted channels (specification §8.18, ADR-0023): the host as the MLS delivery service.
//!
//! The host is not in any channel's group and never holds a group secret. It keeps the public
//! group state (`zaun_community_protocol::crypto::mls::ds::HostGroup`), members' key packages,
//! and the order of commits; it works out who must be added or removed from who may view the
//! channel ([`roster`]), and checks every commit against that before it accepts it.

pub(crate) mod commit;
pub(crate) mod group;
pub(crate) mod publish;
pub(crate) mod roster;
pub(crate) mod sealed;

pub(crate) use roster::{announce, announce_channels};
