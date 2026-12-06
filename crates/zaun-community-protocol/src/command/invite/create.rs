//! `invite.create` (§8.6).

use serde::{Deserialize, Serialize};

use crate::command::object::{AdmissionOverrides, InviteLink};
use crate::command::{BodyError, Validate, check};
use crate::ids::{ChannelId, InviteId, RoleId};
use crate::limits::{INVITE_EXPIRY_MAX_MS, INVITE_MAX_USES, ROLES_PER_MEMBER};

/// `invite.create` (§8.6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Create {
    /// The channel the invitation opens on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// 0 = unlimited, else ≤ 100 000.
    pub max_uses: u32,
    /// Lifetime in seconds (1–2 592 000); `null` = never. Required.
    #[serde(deserialize_with = "check::nullable::deserialize")]
    pub expires_in_s: Option<u64>,
    /// Roles applied when the member leaves `pending`; never `@everyone`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_role_ids: Option<Vec<RoleId>>,
    /// Joins through it start `pending`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_approval: Option<bool>,
    /// Skip the approval queue (needs `APPROVE_MEMBERS`); conflicts with `requires_approval`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_approved: Option<bool>,
    /// Record the actor as sponsor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sponsored: Option<bool>,
    /// Stricter-only admission settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admission_overrides: Option<AdmissionOverrides>,
}

/// `invite.create` response. `link` embeds the secret and is shown once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Created {
    /// Public handle.
    pub invite_id: InviteId,
    /// `zaun://join/…`; redacted in `Debug`.
    pub link: InviteLink,
    /// Expiry, ms; none = never.
    pub expires_at: Option<u64>,
    /// 0 = unlimited.
    pub max_uses: u32,
}

impl Validate for Create {
    /// SPEC: `expires_in_s: 0` would create an already-expired invitation; 1 s is the
    /// minimum. `pre_approved` with `requires_approval` is a bad request (the spec says they
    /// conflict without naming the code).
    fn validate(&self) -> Result<(), BodyError> {
        check::range("max_uses", self.max_uses, 0, INVITE_MAX_USES)?;
        if let Some(secs) = self.expires_in_s {
            check::range("expires_in_s", secs, 1, INVITE_EXPIRY_MAX_MS / 1000)?;
        }
        if let Some(roles) = &self.default_role_ids {
            check::count("default_role_ids", roles.len(), ROLES_PER_MEMBER)?;
            check::not_everyone("default_role_ids", roles)?;
            check::unique("default_role_ids", roles)?;
        }
        if self.pre_approved == Some(true) && self.requires_approval == Some(true) {
            return Err(BodyError::bad(
                "pre_approved",
                "conflicts with requires_approval",
            ));
        }
        self.admission_overrides.map_or(Ok(()), |o| o.check())
    }
}
