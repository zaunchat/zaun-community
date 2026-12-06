//! `member.ban` (§8.3).

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, Validate, check};
use crate::ids::{BanId, MemberId};
use crate::limits::{BAN_DELETE_WINDOW_MAX_MS, REASON_MAX};

impl Validate for BanMember {
    /// Exactly one of `member_id` and `member_ids`; `member_ids` holds 1–100 distinct ids.
    fn validate(&self) -> Result<(), BodyError> {
        match (&self.member_id, &self.member_ids) {
            (Some(_), None) => {}
            (None, Some(ids)) => {
                if ids.is_empty() {
                    return Err(BodyError::bad("member_ids", "at least one member"));
                }
                check::count("member_ids", ids.len(), BAN_TARGETS_MAX)?;
                check::unique("member_ids", ids)?;
            }
            _ => {
                return Err(BodyError::bad(
                    "member_id",
                    "exactly one of member_id and member_ids",
                ));
            }
        }
        check::opt_text("reason", self.reason.as_deref(), (0, REASON_MAX))?;
        check::range(
            "delete_messages_s",
            self.delete_messages_s,
            0,
            BAN_DELETE_WINDOW_MAX_MS / 1000,
        )
    }
}

/// The most members one `member.ban` names in `member_ids` (§12).
pub const BAN_TARGETS_MAX: usize = 100;

/// `member.ban` (§8.3). Exactly one of `member_id` and `member_ids` (1–100, no repeats).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BanMember {
    /// One member: a refusal is the command's error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_id: Option<MemberId>,
    /// Several members, each checked separately: a refused one is listed in `refused`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_ids: Option<Vec<MemberId>>,
    /// ≤ 512 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Delete the member's messages from this many seconds back, 0–604 800.
    pub delete_messages_s: u64,
    /// Revoke the member's unexpired invitations (default true).
    #[serde(default = "yes")]
    pub revoke_invites: bool,
}

const fn yes() -> bool {
    true
}

impl BanMember {
    /// The members to ban, in request order: `member_id` or `member_ids`.
    #[must_use]
    pub fn targets(&self) -> &[MemberId] {
        match (&self.member_id, &self.member_ids) {
            (one @ Some(_), None) => one.as_slice(),
            (None, Some(many)) => many,
            _ => &[],
        }
    }

    /// Whether this is the several-members form.
    #[must_use]
    pub const fn is_bulk(&self) -> bool {
        self.member_ids.is_some()
    }
}

/// `member.ban` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Banned {
    /// The members banned, with their ban records, in request order.
    pub banned: Vec<BanDone>,
    /// The members not banned (only with `member_ids`), in request order.
    pub refused: Vec<BanRefused>,
}

/// One member banned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BanDone {
    /// The member.
    pub member_id: MemberId,
    /// Its ban record (`member.unban` takes it).
    pub ban_id: BanId,
}

/// One member of `member_ids` not banned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BanRefused {
    /// The member.
    pub member_id: MemberId,
    /// Why.
    pub reason: BanRefusal,
}

/// Why one member of `member_ids` was not banned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BanRefusal {
    /// The actor itself (use `community.leave`).
    #[serde(rename = "self")]
    Myself,
    /// H1 or H2: the owner, or a member at or above the actor.
    Hierarchy,
    /// No such member, or one the actor cannot see.
    NotFound,
    /// Already banned.
    AlreadyBanned,
}
