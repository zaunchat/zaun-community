//! State-free checks of the membership and admission commands.

use super::{
    Approve, Pending, PolicyGet, PolicyUpdate, REJECT_COOLDOWN_MAX_S, Reject, Request, Restore,
    Suspend,
};
use crate::command::object::admission_mask;
use crate::command::{BodyError, Validate, check};
use crate::limits::{PAGE_SMALL, PENDING_EXPIRY_MAX_MS, REASON_MAX, REQUEST_NOTE_MAX};

impl Validate for Request {
    fn validate(&self) -> Result<(), BodyError> {
        self.profile.check()?;
        check::opt_text("note", self.note.as_deref(), (0, REQUEST_NOTE_MAX))
    }
}

impl Validate for Approve {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for Reject {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("reason", self.reason.as_deref(), (0, REASON_MAX))?;
        self.cooldown_s.map_or(Ok(()), |s| {
            check::range("cooldown_s", s, 0, REJECT_COOLDOWN_MAX_S)
        })
    }
}

impl Validate for Suspend {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("reason", self.reason.as_deref(), (0, REASON_MAX))?;
        self.until.map_or(Ok(()), |u| check::json_safe("until", u))
    }
}

impl Validate for Restore {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for Pending {
    /// SPEC: §8.9 gives `limit ≤ 100`; §12's page-size row omits `membership.pending`.
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, PAGE_SMALL)
    }
}

impl Validate for PolicyGet {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for PolicyUpdate {
    /// SPEC: "any policy field" is read as "at least one". A non-empty `verification` is
    /// `UNSUPPORTED_FEATURE` (reserved, §8.11). Durations and counts have no stated bounds
    /// except `pending_expiry_s` (≤ 30 days, §12); the others must be below 2^53.
    fn validate(&self) -> Result<(), BodyError> {
        let p = self;
        let untouched = p.level.is_keep()
            && p.requires_approval.is_keep()
            && p.waiting_period_s.is_keep()
            && p.probation_period_s.is_keep()
            && p.probation_activity_min.is_keep()
            && p.newcomer_restrictions.is_keep()
            && p.join_rate.is_keep()
            && p.pending_expiry_s.is_keep()
            && p.invite_creation.is_keep()
            && p.verification.is_keep();
        if untouched {
            return Err(BodyError::bad("body", "no field to update"));
        }
        check::not_null("level", &p.level)?;
        check::not_null("requires_approval", &p.requires_approval)?;
        check::not_null("waiting_period_s", &p.waiting_period_s)?;
        check::not_null("probation_period_s", &p.probation_period_s)?;
        check::not_null("probation_activity_min", &p.probation_activity_min)?;
        check::not_null("newcomer_restrictions", &p.newcomer_restrictions)?;
        check::not_null("join_rate", &p.join_rate)?;
        check::not_null("pending_expiry_s", &p.pending_expiry_s)?;
        check::not_null("invite_creation", &p.invite_creation)?;
        check::not_null("verification", &p.verification)?;
        if let Some(s) = check::set(&p.waiting_period_s) {
            check::json_safe("waiting_period_s", *s)?;
        }
        if let Some(s) = check::set(&p.probation_period_s) {
            check::json_safe("probation_period_s", *s)?;
        }
        if let Some(s) = check::set(&p.pending_expiry_s) {
            check::range("pending_expiry_s", *s, 1, PENDING_EXPIRY_MAX_MS / 1000)?;
        }
        if let Some(mask) = check::set(&p.newcomer_restrictions) {
            admission_mask("newcomer_restrictions", *mask)?;
        }
        match check::set(&p.verification) {
            Some(v) if !v.is_empty() => Err(BodyError::unsupported("verification")),
            _ => Ok(()),
        }
    }
}
