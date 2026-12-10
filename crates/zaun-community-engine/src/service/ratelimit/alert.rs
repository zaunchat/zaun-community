//! What the limiter tells moderators (specification §12 "Rate limits"): a raid, or a member
//! cooling down a second time or more. Each is audited (`ratelimit.raid`,
//! `ratelimit.cooldown`, the host as actor) and posted as `safety.alert` to the owner and
//! `MANAGE_SAFETY` holders, by the engine's 1 s pass in a transaction of its own.

use rusqlite::Connection;
use serde_json::json;
use zaun_community_protocol::event::{SafetyAlert, SafetyAlertKind};
use zaun_community_protocol::ids::AuditId;

use crate::prelude::*;
use crate::repo::audit::{self, AuditRecord};
use crate::service::lockdown::emit::to_members;
use crate::service::ratelimit::limiter::{Limiter, Who};
use crate::service::ratelimit::offenders::{DECAY_MS, Escalation};
use crate::service::ratelimit::raid::RaidStart;
use crate::service::resolve_audience;

/// Alerts waiting for the next pass at most; past it they are dropped (still in the log).
const ALERTS_MAX: usize = 64;

/// One alert for a community's moderators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alert {
    /// A raid began.
    Raid(RaidStart),
    /// A member's cooldown of `level` (2 or more) began.
    Abuse {
        /// The community.
        community: CommunityId,
        /// The member.
        member: MemberId,
        /// The cooldown's level.
        level: u8,
        /// When it ends.
        until: u64,
    },
}

impl Limiter {
    /// A sender's cooldown began: counted, and a member's second or later is an alert.
    pub(super) fn escalated(&mut self, who: Who, up: Escalation) {
        self.stats.cooldowns += 1;
        if let Who::Member(community, member) = who
            && up.level >= 2
        {
            self.push_alert(Alert::Abuse {
                community,
                member,
                level: up.level,
                until: up.until,
            });
        }
    }

    /// One admission to `c` at `now` (`raid.rs`); a raid it starts is an alert.
    pub fn joined(&mut self, c: CommunityId, now: u64) {
        if let Some(r) = self.raids.joined(c, now, &self.abuse) {
            self.stats.raids += 1;
            self.push_alert(Alert::Raid(r));
        }
    }

    /// Whether `c` is under a raid at `now`.
    #[must_use]
    pub fn raided(&self, c: CommunityId, now: u64) -> bool {
        self.raids.active(c, now)
    }

    fn push_alert(&mut self, a: Alert) {
        if self.alerts.len() < ALERTS_MAX {
            self.alerts.push(a);
        }
    }

    /// The alerts to post now.
    pub fn take_alerts(&mut self) -> Vec<Alert> {
        std::mem::take(&mut self.alerts)
    }
}

/// Audits `a` and posts its `safety.alert` (§9.2 member stream).
///
/// # Errors
/// SQLite, RNG or serialisation errors.
pub(crate) fn post(tx: &Connection, a: Alert, now: u64) -> Result<(), ServiceError> {
    let (c, action, target, alert) = match a {
        Alert::Raid(r) => (
            r.community,
            "ratelimit.raid",
            None,
            SafetyAlert {
                kind: SafetyAlertKind::Raid,
                member_id: None,
                count: r.joins,
                window_s: r.window_s,
                until: r.until,
                suggestion: Some("lockdown".to_owned()),
            },
        ),
        Alert::Abuse {
            community,
            member,
            level,
            until,
        } => (
            community,
            "ratelimit.cooldown",
            Some(member),
            SafetyAlert {
                kind: SafetyAlertKind::Abuse,
                member_id: Some(member),
                count: u32::from(level),
                window_s: u32::try_from(DECAY_MS / 1000).unwrap_or(u32::MAX),
                until,
                suggestion: None,
            },
        ),
    };
    let rec = AuditRecord {
        audit_id: AuditId::random()?,
        actor: None,
        action,
        target_kind: if target.is_some() {
            "member"
        } else {
            "community"
        },
        target_id: target.map(|m| m.as_bytes().to_vec()),
        channel_id: None,
        reason: None,
        changes: json!({ "count": [null, alert.count], "until": [null, alert.until] }).to_string(),
    };
    audit::insert(tx, c, &rec, now)?;
    let holders = Audience::Permission(Permissions::MANAGE_SAFETY);
    let to = resolve_audience(tx, c, &holders, now)?;
    to_members(tx, c, now, None, &Event::SafetyAlert(alert), &to)
}
