//! Invitation shapes (specification §8.6, governance §6, permissions §4.7).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::bits::Permissions;
use crate::command::{BodyError, check};
use crate::ids::{ChannelId, InviteId, MemberId};
use crate::model::MembershipState;

/// A `zaun://join/…` link. It embeds the [`crate::ids::InviteSecret`], so `Debug` is
/// redacted; the text is reachable only through [`InviteLink::expose`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct InviteLink(String);

impl InviteLink {
    /// Wraps a link built by the host.
    #[must_use]
    pub const fn new(link: String) -> Self {
        Self(link)
    }

    /// The link text, for the one place it is shown.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for InviteLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("InviteLink(<redacted>)")
    }
}

/// One entry of `invite.list` (§8.6). Never carries the secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteSummary {
    /// Public handle.
    pub invite_id: InviteId,
    /// The issuing member.
    pub creator_id: MemberId,
    /// Redemptions so far (pending requests count).
    pub uses: u32,
    /// 0 = unlimited.
    pub max_uses: u32,
    /// Expiry, ms; none = never.
    pub expires_at: Option<u64>,
    /// The channel the invitation opens on, if any.
    pub channel_id: Option<ChannelId>,
    /// Joins through it start `pending`.
    pub requires_approval: bool,
    /// The creator sponsors members admitted through it.
    pub sponsored: bool,
}

/// One entry of `invite.uses` (§8.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteUse {
    /// The admitted member.
    pub member_id: MemberId,
    /// Admission time, ms.
    pub joined_at: u64,
    /// Current state.
    pub state: MembershipState,
}

/// `invite.create.admission_overrides`: stricter-only admission settings (§8.6).
///
/// SPEC: the shape is never defined. permissions §4.7 lists "approval required where it was
/// not, longer probation, more newcomer restrictions"; this models those plus the waiting
/// period and activity minimum. Whether each value is stricter needs the community policy,
/// so that check is the engine's; other policy fields sent here are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AdmissionOverrides {
    /// Require approval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_approval: Option<bool>,
    /// Longer waiting period, s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_period_s: Option<u64>,
    /// Longer probation, s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probation_period_s: Option<u64>,
    /// Higher activity requirement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probation_activity_min: Option<u32>,
    /// More newcomer restrictions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newcomer_restrictions: Option<Permissions>,
}

impl AdmissionOverrides {
    pub(crate) fn check(&self) -> Result<(), BodyError> {
        for value in [self.waiting_period_s, self.probation_period_s]
            .into_iter()
            .flatten()
        {
            check::json_safe("admission_overrides", value)?;
        }
        match self.newcomer_restrictions {
            Some(mask) => super::admission::check_newcomer_mask("admission_overrides", mask),
            None => Ok(()),
        }
    }
}
