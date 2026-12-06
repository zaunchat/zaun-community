//! [`Resolved`]: the objects an interaction's options name (§8.14).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::command::object::{Attachment, Channel, Member, Message, Role};
use crate::ids::{AttachmentId, ChannelId, MemberId, MessageId, RoleId};

/// Objects an interaction refers to, resolved by the host.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Resolved {
    /// Members.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub members: BTreeMap<MemberId, Member>,
    /// Roles.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub roles: BTreeMap<RoleId, Role>,
    /// Channels.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub channels: BTreeMap<ChannelId, Channel>,
    /// Messages.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub messages: BTreeMap<MessageId, Message>,
    /// Attachments.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attachments: BTreeMap<AttachmentId, Attachment>,
}

impl Resolved {
    /// Nothing resolved.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}
