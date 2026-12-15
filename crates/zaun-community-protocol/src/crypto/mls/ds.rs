//! The host's side of an encrypted channel (ADR-0023): the MLS delivery service.
//!
//! The host is not in the group. It tracks the group's public state (OpenMLS's
//! `PublicGroup`: the ratchet tree and group context, no secrets) from the creator's group info
//! and from every commit, which members send as public messages. With it the host:
//! - checks a commit's signature, adds and removals before ordering it ([`HostGroup::stage`]);
//! - serves the ratchet tree to joiners ([`HostGroup::tree`]);
//! - knows which member holds which leaf ([`HostGroup::members`]);
//! - checks that a sealed message names the group and its current epoch
//!   ([`sealed_epoch`]) without being able to open it.
//!
//! A member's credential is a basic credential holding its 16-byte `MemberId`, and its leaf
//! signature key is its member key: [`check_key_package`] checks both against the roster.

use openmls::prelude::tls_codec::{Deserialize as _, Serialize as _};
use openmls::prelude::{
    BasicCredential, ContentType, Credential, GroupId, KeyPackageIn, LeafNodeIndex,
    MlsMessageBodyIn, MlsMessageIn, ProcessedMessageContent, ProposalStore, ProtocolVersion,
    PublicGroup, RatchetTreeIn, Sender, StagedCommit,
};
use openmls_memory_storage::MemoryStorage;

use super::{CIPHERSUITE, ZaunCrypto};
use crate::ids::{ChannelId, MemberId};

/// Why the host refuses an MLS object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DsError {
    /// Not a well-formed object of the expected kind.
    #[error("malformed {0}")]
    Malformed(&'static str),
    /// Well-formed, but refused: a bad signature, another group or suite, or a change the
    /// group does not allow.
    #[error("invalid {0}")]
    Invalid(&'static str),
    /// Made in another epoch.
    #[error("stale epoch")]
    Stale,
    /// The stored state does not load (a host bug or corruption).
    #[error("stored group state does not load")]
    Storage,
}

/// The MLS group id of an encrypted channel: its 16 id bytes.
#[must_use]
pub fn group_id(channel: ChannelId) -> GroupId {
    GroupId::from_slice(channel.as_bytes())
}

/// The member a credential names, if it is a basic credential holding a `MemberId`.
#[must_use]
pub fn credential_member(credential: &Credential) -> Option<MemberId> {
    let basic = BasicCredential::try_from(credential.clone()).ok()?;
    let bytes: [u8; 16] = basic.identity().try_into().ok()?;
    Some(MemberId::from_bytes(bytes))
}

/// A checked key package: valid, of the Zaun suite, signed by `member_key`, naming `member`.
///
/// # Errors
/// [`DsError::Malformed`] or [`DsError::Invalid`].
pub fn check_key_package(bytes: &[u8], member: MemberId, member_key: &[u8]) -> Result<(), DsError> {
    let kp = KeyPackageIn::tls_deserialize_exact(bytes)
        .map_err(|_| DsError::Malformed("key package"))?
        .validate(&ZaunCrypto, ProtocolVersion::Mls10)
        .map_err(|_| DsError::Invalid("key package"))?;
    if kp.ciphersuite() != CIPHERSUITE {
        return Err(DsError::Invalid("key package suite"));
    }
    let leaf = kp.leaf_node();
    if leaf.signature_key().as_slice() != member_key {
        return Err(DsError::Invalid("key package leaf key"));
    }
    if credential_member(leaf.credential()) != Some(member) {
        return Err(DsError::Invalid("key package credential"));
    }
    Ok(())
}

/// The epoch of a sealed message (an MLS private message of `channel`'s group carrying
/// application data).
///
/// # Errors
/// [`DsError::Malformed`], or [`DsError::Invalid`] for another group or a non-application
/// message.
pub fn sealed_epoch(channel: ChannelId, sealed: &[u8]) -> Result<u64, DsError> {
    let MlsMessageBodyIn::PrivateMessage(pm) = MlsMessageIn::tls_deserialize_exact(sealed)
        .map_err(|_| DsError::Malformed("sealed"))?
        .extract()
    else {
        return Err(DsError::Invalid("sealed: not a private message"));
    };
    if pm.group_id() != &group_id(channel) {
        return Err(DsError::Invalid("sealed: another group"));
    }
    if pm.content_type() != ContentType::Application {
        return Err(DsError::Invalid("sealed: not application data"));
    }
    Ok(pm.epoch().as_u64())
}

/// A group member as the public tree shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupMember {
    /// Its leaf.
    pub leaf: u32,
    /// The member.
    pub member: MemberId,
    /// Its leaf signature key: the member key it joined with.
    pub key: Vec<u8>,
}

/// A commit the host checked and has not applied yet.
#[derive(Debug)]
pub struct Staged {
    /// Who committed.
    pub committer: MemberId,
    /// Added members with their key packages (TLS bytes).
    pub adds: Vec<(MemberId, Vec<u8>)>,
    /// Removed members.
    pub removes: Vec<MemberId>,
    /// Whether the commit carries an update path.
    pub has_path: bool,
    commit: StagedCommit,
}

/// The public state of one encrypted channel's group.
pub struct HostGroup {
    channel: ChannelId,
    storage: MemoryStorage,
    group: PublicGroup,
}

impl std::fmt::Debug for HostGroup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostGroup")
            .field("channel", &self.channel)
            .field("epoch", &self.epoch())
            .finish_non_exhaustive()
    }
}

impl HostGroup {
    /// The group a member created: `group_info` signed by its only member, at epoch 0, of
    /// `channel`'s group id and the Zaun suite, with `tree`.
    ///
    /// # Errors
    /// [`DsError`] for anything else.
    pub fn create(channel: ChannelId, group_info: &[u8], tree: &[u8]) -> Result<Self, DsError> {
        let MlsMessageBodyIn::GroupInfo(info) = MlsMessageIn::tls_deserialize_exact(group_info)
            .map_err(|_| DsError::Malformed("group_info"))?
            .extract()
        else {
            return Err(DsError::Malformed("group_info"));
        };
        let tree =
            RatchetTreeIn::tls_deserialize_exact(tree).map_err(|_| DsError::Malformed("tree"))?;
        let ctx = info.group_context();
        if ctx.group_id() != &group_id(channel) {
            return Err(DsError::Invalid("group_info: another group"));
        }
        if ctx.ciphersuite() != CIPHERSUITE {
            return Err(DsError::Invalid("group_info: suite"));
        }
        if ctx.epoch().as_u64() != 0 {
            return Err(DsError::Invalid("group_info: not epoch 0"));
        }
        let storage = MemoryStorage::default();
        let (group, _) =
            PublicGroup::from_external(&ZaunCrypto, &storage, tree, info, ProposalStore::new())
                .map_err(|_| DsError::Invalid("group_info"))?;
        let this = Self {
            channel,
            storage,
            group,
        };
        let members = this.members();
        if members.len() != 1 {
            return Err(DsError::Invalid("tree: more than its creator"));
        }
        Ok(this)
    }

    /// Loads the state [`HostGroup::to_bytes`] saved.
    ///
    /// # Errors
    /// [`DsError::Storage`].
    pub fn load(channel: ChannelId, bytes: &[u8]) -> Result<Self, DsError> {
        let storage = super::store::decode(bytes).ok_or(DsError::Storage)?;
        let group = PublicGroup::load(&storage, &group_id(channel))
            .map_err(|_| DsError::Storage)?
            .ok_or(DsError::Storage)?;
        Ok(Self {
            channel,
            storage,
            group,
        })
    }

    /// The state to store.
    ///
    /// # Errors
    /// [`DsError::Storage`].
    pub fn to_bytes(&self) -> Result<Vec<u8>, DsError> {
        super::store::encode(&self.storage).ok_or(DsError::Storage)
    }

    /// The current epoch.
    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.group.group_context().epoch().as_u64()
    }

    /// The members, in leaf order. A leaf whose credential is not a member's is left out
    /// (no commit the host accepts creates one).
    #[must_use]
    pub fn members(&self) -> Vec<GroupMember> {
        self.group
            .members()
            .filter_map(|m| {
                Some(GroupMember {
                    leaf: m.index.u32(),
                    member: credential_member(&m.credential)?,
                    key: m.signature_key,
                })
            })
            .collect()
    }

    /// The ratchet tree, TLS-encoded, for joiners.
    ///
    /// # Errors
    /// [`DsError::Storage`] if it does not encode.
    pub fn tree(&self) -> Result<Vec<u8>, DsError> {
        self.group
            .export_ratchet_tree()
            .tls_serialize_detached()
            .map_err(|_| DsError::Storage)
    }

    fn member_at(&self, leaf: LeafNodeIndex) -> Option<MemberId> {
        self.group
            .leaf(leaf)
            .and_then(|l| credential_member(l.credential()))
    }

    /// Checks `commit` (a public message of this group's current epoch, from a member)
    /// without applying it. Only additions and removals are allowed.
    ///
    /// # Errors
    /// [`DsError::Stale`] for another epoch, [`DsError::Malformed`], [`DsError::Invalid`].
    pub fn stage(&self, commit: &[u8]) -> Result<Staged, DsError> {
        let msg = MlsMessageIn::tls_deserialize_exact(commit)
            .map_err(|_| DsError::Malformed("commit"))?;
        let MlsMessageBodyIn::PublicMessage(pm) = msg.extract() else {
            return Err(DsError::Invalid("commit: not a public message"));
        };
        if pm.group_id() != self.group.group_id() {
            return Err(DsError::Invalid("commit: another group"));
        }
        if pm.epoch() != self.group.group_context().epoch() {
            return Err(DsError::Stale);
        }
        let processed = self
            .group
            .process_message(&ZaunCrypto, pm)
            .map_err(|_| DsError::Invalid("commit"))?;
        let Sender::Member(sender) = *processed.sender() else {
            return Err(DsError::Invalid("commit: not from a member"));
        };
        let committer = self
            .member_at(sender)
            .ok_or(DsError::Invalid("commit: sender"))?;
        let ProcessedMessageContent::StagedCommitMessage(staged) = processed.into_content() else {
            return Err(DsError::Invalid("commit: not a commit"));
        };
        let total = staged.queued_proposals().count();
        let mut adds = Vec::new();
        for add in staged.add_proposals() {
            let kp = add.add_proposal().key_package();
            let leaf = kp.leaf_node();
            let member = credential_member(leaf.credential())
                .ok_or(DsError::Invalid("commit: added credential"))?;
            let bytes = kp
                .tls_serialize_detached()
                .map_err(|_| DsError::Malformed("commit"))?;
            adds.push((member, bytes));
        }
        let mut removes = Vec::new();
        for remove in staged.remove_proposals() {
            let leaf = remove.remove_proposal().removed();
            removes.push(
                self.member_at(leaf)
                    .ok_or(DsError::Invalid("commit: removed leaf"))?,
            );
        }
        if adds.len() + removes.len() != total || total == 0 {
            return Err(DsError::Invalid(
                "commit: only additions and removals are allowed",
            ));
        }
        Ok(Staged {
            committer,
            adds,
            removes,
            has_path: staged.update_path_leaf_node().is_some(),
            commit: *staged,
        })
    }

    /// Applies a commit [`HostGroup::stage`] checked, then checks that `group_info` is the
    /// new epoch's (its group context equals the merged one).
    ///
    /// # Errors
    /// [`DsError::Malformed`] or [`DsError::Invalid`] for the group info (the state is
    /// already merged: the caller drops this value and keeps the stored state).
    pub fn merge(&mut self, staged: Staged, group_info: &[u8]) -> Result<(), DsError> {
        self.group
            .merge_commit(&self.storage, staged.commit)
            .map_err(|_| DsError::Storage)?;
        let MlsMessageBodyIn::GroupInfo(info) = MlsMessageIn::tls_deserialize_exact(group_info)
            .map_err(|_| DsError::Malformed("group_info"))?
            .extract()
        else {
            return Err(DsError::Malformed("group_info"));
        };
        if info.group_context() != self.group.group_context() {
            return Err(DsError::Invalid("group_info: not the new epoch's"));
        }
        Ok(())
    }
}
