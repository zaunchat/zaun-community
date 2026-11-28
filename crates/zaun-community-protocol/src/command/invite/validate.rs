//! State-free checks of the invitation commands.

use super::{Create, List, Redeem, Revoke, Uses};
use crate::command::{BodyError, Validate, check};
use crate::limits::{INVITE_EXPIRY_MAX_MS, INVITE_MAX_USES, PAGE_SMALL, ROLES_PER_MEMBER};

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

impl Validate for Redeem {
    fn validate(&self) -> Result<(), BodyError> {
        self.profile.check()
    }
}

impl Validate for Revoke {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for List {
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, PAGE_SMALL)
    }
}

impl Validate for Uses {
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, PAGE_SMALL)
    }
}
