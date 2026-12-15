//! Encrypted channels (ADR-0023): the host as MLS delivery service.
//!
//! An encrypted channel (`Channel.encrypted`) has one MLS group whose members are the members
//! who may view the channel. The host is not in the group. It:
//! - keeps each member's key packages and hands one out when that member must be added;
//! - tells the group's members who must be added or removed ([`Roster`],
//!   `e2ee.roster_due`), from the channel's permissions;
//! - orders commits: the first valid commit for the current epoch wins, the others get
//!   `EPOCH_STALE`. It checks each commit's adds and removals against who may view the
//!   channel, keeps the public ratchet tree, and passes each joiner its welcome;
//! - stores messages as the members sealed them (`message.send` `sealed`).
//!
//! MLS objects are opaque here; their format and cryptography are `crypto::mls`.

use crate::prelude::*;

use super::object::Opaque;
use super::{BodyError, Validate, check};
use crate::limits::{
    E2EE_COMMIT_MAX, E2EE_GROUP_INFO_MAX, E2EE_INITIAL_TREE_MAX, E2EE_KEY_PACKAGE_MAX,
    E2EE_KEY_PACKAGES_PER_PUBLISH, E2EE_WELCOME_MAX,
};

fn opaque(field: &str, value: &Opaque, max: usize) -> Result<(), BodyError> {
    if value.is_empty() {
        return Err(BodyError::bad(field, "empty"));
    }
    if value.len() > max {
        return Err(BodyError::too_large(field, max));
    }
    Ok(())
}

/// `e2ee.key_packages.publish`: one-time key packages for this member's next additions to
/// encrypted channels' groups, and optionally a last-resort one, used when none is left.
/// Every package's leaf key must be the member's own key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyPackagesPublish {
    /// Up to [`E2EE_KEY_PACKAGES_PER_PUBLISH`] key packages, each at most
    /// [`E2EE_KEY_PACKAGE_MAX`] bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub key_packages: Vec<Opaque>,
    /// Replaces the member's last-resort key package.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_resort: Option<Opaque>,
}

/// The `e2ee.key_packages.publish` response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyPackagesHeld {
    /// One-time key packages the host now holds for the member.
    pub held: u32,
    /// Whether the host holds a last-resort key package for the member.
    pub last_resort: bool,
}

/// `e2ee.group.create`: the first group of an encrypted channel, with its creator as the only
/// member at epoch 0. The first one wins; a channel that already has a group is `CONFLICT`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupCreate {
    /// The encrypted channel (or on the envelope).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// The signed group info.
    pub group_info: Opaque,
    /// The ratchet tree (one leaf).
    pub tree: Opaque,
}

/// `e2ee.group.get`: the group's current signed group info and a page of its ratchet tree,
/// for a joiner or a member that lost its state. Members who may view the channel only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupGet {
    /// The encrypted channel (or on the envelope).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// The tree page's first byte; 0 for the first page.
    #[serde(default)]
    pub tree_offset: u32,
    /// The epoch whose tree to serve: a joiner's welcome epoch, which the host keeps for a
    /// while (the newest 16 epochs that added members). Absent: the current one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epoch: Option<u64>,
}

/// The `e2ee.group.create` and `e2ee.group.get` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// The channel.
    pub channel_id: ChannelId,
    /// The epoch of `tree`: the one asked for, else the current one.
    pub epoch: u64,
    /// The latest signed group info a member published (the current epoch's).
    pub group_info: Opaque,
    /// Up to `E2EE_TREE_PAGE` bytes of the TLS-encoded ratchet tree from `tree_offset`.
    pub tree: Opaque,
    /// Where this page starts.
    pub tree_offset: u32,
    /// The whole tree's length; the client asks again from `tree_offset + tree.len()` until
    /// it has it all, for the same `epoch`.
    pub tree_len: u32,
}

/// `e2ee.roster.get`: the group's members and the changes due. Group members only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RosterGet {
    /// The encrypted channel (or on the envelope).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
}

/// A member to add, with the key package the host set aside for that addition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Due {
    /// The member.
    pub member_id: MemberId,
    /// Its key package.
    pub key_package: Opaque,
}

/// The `e2ee.roster.get` response and the body of `e2ee.roster_due`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Roster {
    /// The channel.
    pub channel_id: ChannelId,
    /// Whether the channel has a group yet: without one, any member who may view the
    /// channel creates it with `e2ee.group.create`.
    pub has_group: bool,
    /// The current epoch (0 without a group).
    pub epoch: u64,
    /// The group's members now, in leaf order.
    pub members: Vec<MemberId>,
    /// Members who may now view the channel and are not in the group, each with a key
    /// package; those without any key package are left out until they publish one.
    pub add: Vec<Due>,
    /// Group members who may no longer view the channel. While this is not empty, no sealed
    /// message is accepted (`COMMIT_REQUIRED`): a removal comes before anything new.
    pub remove: Vec<MemberId>,
}

/// `e2ee.commit`: the next epoch of an encrypted channel's group. A commit carries either
/// removals (with an update path) or at most `E2EE_ADDS_PER_COMMIT` additions (without one),
/// and only members the roster lists. Group members only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    /// The encrypted channel (or on the envelope).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// The epoch the commit was made in: the group's current one, else `EPOCH_STALE`.
    pub epoch: u64,
    /// The MLS commit, a public message.
    pub commit: Opaque,
    /// The signed group info of the new epoch.
    pub group_info: Opaque,
    /// The welcome for the members the commit adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub welcome: Option<Opaque>,
}

/// The `e2ee.commit` response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Committed {
    /// The new epoch.
    pub epoch: u64,
    /// The `channel_seq` of the `e2ee.committed` event.
    pub sequence: u64,
}

impl Validate for KeyPackagesPublish {
    fn validate(&self) -> Result<(), BodyError> {
        if self.key_packages.is_empty() && self.last_resort.is_none() {
            return Err(BodyError::bad("body", "nothing to publish"));
        }
        check::count(
            "key_packages",
            self.key_packages.len(),
            E2EE_KEY_PACKAGES_PER_PUBLISH,
        )?;
        check::unique("key_packages", &self.key_packages)?;
        self.key_packages
            .iter()
            .try_for_each(|k| opaque("key_packages", k, E2EE_KEY_PACKAGE_MAX))?;
        self.last_resort
            .as_ref()
            .map_or(Ok(()), |k| opaque("last_resort", k, E2EE_KEY_PACKAGE_MAX))
    }
}

impl Validate for GroupCreate {
    fn validate(&self) -> Result<(), BodyError> {
        opaque("group_info", &self.group_info, E2EE_GROUP_INFO_MAX)?;
        opaque("tree", &self.tree, E2EE_INITIAL_TREE_MAX)
    }
}

impl Validate for GroupGet {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for RosterGet {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for Commit {
    fn validate(&self) -> Result<(), BodyError> {
        opaque("commit", &self.commit, E2EE_COMMIT_MAX)?;
        opaque("group_info", &self.group_info, E2EE_GROUP_INFO_MAX)?;
        self.welcome
            .as_ref()
            .map_or(Ok(()), |w| opaque("welcome", w, E2EE_WELCOME_MAX))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn blob(n: usize) -> Opaque {
        Opaque(vec![7; n])
    }

    #[test]
    fn publish_limits() {
        let ok = KeyPackagesPublish {
            key_packages: vec![blob(11_213), Opaque(vec![8; 11_213])],
            last_resort: None,
        };
        ok.validate().unwrap();
        let empty = KeyPackagesPublish {
            key_packages: vec![],
            last_resort: None,
        };
        assert!(empty.validate().is_err());
        let too_many = KeyPackagesPublish {
            key_packages: (0..4u8).map(|i| Opaque(vec![i; 10])).collect(),
            last_resort: None,
        };
        assert!(too_many.validate().is_err());
        let dup = KeyPackagesPublish {
            key_packages: vec![blob(10), blob(10)],
            last_resort: None,
        };
        assert!(dup.validate().is_err());
        let big = KeyPackagesPublish {
            key_packages: vec![],
            last_resort: Some(blob(E2EE_KEY_PACKAGE_MAX + 1)),
        };
        assert!(big.validate().is_err());
    }

    #[test]
    fn commit_limits() {
        let c = Commit {
            channel_id: None,
            epoch: 3,
            commit: blob(80_153),
            group_info: blob(4_000),
            welcome: None,
        };
        c.validate().unwrap();
        let c = Commit {
            commit: blob(E2EE_COMMIT_MAX + 1),
            ..c
        };
        assert!(c.validate().is_err());
    }

    #[test]
    fn roster_round_trips() {
        let r = Roster {
            channel_id: ChannelId::from_bytes([1; 16]),
            has_group: true,
            epoch: 4,
            members: vec![MemberId::from_bytes([2; 16])],
            add: vec![Due {
                member_id: MemberId::from_bytes([3; 16]),
                key_package: blob(3),
            }],
            remove: vec![],
        };
        let json = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<Roster>(&json).unwrap(), r);
    }
}
