//! Pieces of `community.create`: the creation policy, validity errors, the initial rows.

use zaun_community_protocol::ids::RoleId;
use zaun_community_protocol::model::{ChannelKind, HistoryAccess};
use zaun_community_protocol::signed::ValidityError;

use crate::CreationPolicy;
use crate::prelude::*;
use crate::repo::channels::ChannelRecord;
use crate::repo::roles::RoleRecord;
use crate::service::common::defaults;

/// Whether the host's creation policy admits community `c`.
pub(crate) fn creation_allowed(policy: &CreationPolicy, c: CommunityId) -> bool {
    match policy {
        CreationPolicy::Closed => false,
        CreationPolicy::AllowList(ids) => ids.contains(&c),
        CreationPolicy::Open => true,
    }
}

/// Which signed object a validity failure blames.
pub(crate) fn validity_object(e: ValidityError) -> &'static str {
    match e {
        ValidityError::Delegation(_)
        | ValidityError::DelegationHash
        | ValidityError::DelegationEpoch
        | ValidityError::DelegationCommunity
        | ValidityError::NotYetValid
        | ValidityError::Expired
        | ValidityError::NoDelegation => "delegation",
        _ => "descriptor",
    }
}

/// The `@everyone` role of a new community.
pub(crate) fn everyone(now: u64) -> RoleRecord {
    RoleRecord {
        role_id: RoleId::EVERYONE,
        name: "@everyone".to_owned(),
        permissions: defaults::EVERYONE,
        position: 0,
        color: None,
        hoist: false,
        mentionable: false,
        created_at: now,
        managed_by: None,
    }
}

/// The `general` text channel of a new community.
pub(crate) fn general_channel(id: ChannelId, now: u64) -> ChannelRecord {
    ChannelRecord {
        channel_id: id,
        kind: ChannelKind::Text,
        name: defaults::GENERAL.to_owned(),
        topic: None,
        parent_id: None,
        position: 0,
        sync_with_parent: false,
        slowmode_s: 0,
        locked: false,
        typing: zaun_community_protocol::model::TypingMode::Named,
        retention_s: None,
        retention_count: None,
        history: HistoryAccess::Full,
        history_rev: 1,
        created_at: now,
        user_limit: None,
        encrypted: false,
        bitrate: None,
    }
}
