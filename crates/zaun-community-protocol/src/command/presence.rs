//! A member's custom status text (`member.status.set`, kept by the host) and the current
//! presences (`presence.list`, live only) (specification §8.3, §10.5).

use serde::{Deserialize, Serialize};

use super::{BodyError, Validate, check};
use crate::command::object::Member;
use crate::event::PresenceSignal;
use crate::ids::MemberId;
use crate::limits::{ACTIVITY_MAX, PAGE_LARGE};

/// `member.status.set`: replaces the actor's custom status. A body with neither `text` nor
/// `emoji` clears it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StatusSet {
    /// 1–128 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// A Unicode emoji.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    /// When the host clears it, ms since the epoch; absent: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
}

impl StatusSet {
    /// Whether this clears the status.
    #[must_use]
    pub const fn clears(&self) -> bool {
        self.text.is_none() && self.emoji.is_none()
    }
}

impl Validate for StatusSet {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("text", self.text.as_deref(), (1, ACTIVITY_MAX))?;
        if let Some(e) = &self.emoji {
            check::emoji("emoji", e)?;
        }
        match self.expires_at {
            Some(_) if self.clears() => Err(BodyError::bad("expires_at", "nothing to expire")),
            Some(at) => check::json_safe("expires_at", at),
            None => Ok(()),
        }
    }
}

/// `presence.list`: the presences of the community's connected, visible members, by member
/// id. `{}` asks for all of them in one answer, as before (the answer still stops at the byte
/// budget, with `next`). With `limit` the list comes a page at a time; with `members`, each
/// page also carries the member objects of the members it lists, so a client can show who is
/// online without loading every member. Hosts before zaun-host 0.11.0 ignore the three
/// fields and answer with the whole list and no members.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct List {
    /// Page start (exclusive): the last member of the previous page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<MemberId>,
    /// 1–200 presences per page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Also send the listed members' member objects.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub members: bool,
}

impl Validate for List {
    fn validate(&self) -> Result<(), BodyError> {
        if let Some(limit) = self.limit {
            check::page(limit, PAGE_LARGE)?;
        }
        Ok(())
    }
}

/// `presence.list` response: one entry per member not `offline` (members missing from the
/// list are offline).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presences {
    /// The presences, as `signal.presence` events carry them.
    pub presences: Vec<PresenceSignal>,
    /// The `after` of the next page; absent on the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<MemberId>,
    /// How many members are not offline, on every page together (hosts from zaun-host
    /// 0.11.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    /// Admitted members, as the snapshot's `member_count` (hosts from zaun-host 0.11.0): with
    /// `count`, what a member list needs for its headings before it loads anyone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_count: Option<u32>,
    /// With `members`: the listed members' member objects, as `member.get` shows them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<Member>,
}
