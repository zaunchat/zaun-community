//! State-free checks of the member commands.

use super::{BanMember, Bans, Get, Kick, List, RolesUpdate, Timeout, Unban, Update};
use crate::command::{BodyError, Validate, check};
use crate::limits::{
    BAN_DELETE_WINDOW_MAX_MS, DISPLAY_NAME, PAGE_LARGE, PAGE_SMALL, REASON_MAX, ROLES_PER_MEMBER,
};

impl Validate for List {
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, PAGE_LARGE)
    }
}

impl Validate for Get {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for Update {
    fn validate(&self) -> Result<(), BodyError> {
        check::text("display_name", &self.display_name, DISPLAY_NAME)
    }
}

impl Validate for RolesUpdate {
    /// `@everyone` is never listed; no role twice (across both lists); at least one entry.
    fn validate(&self) -> Result<(), BodyError> {
        if self.add.is_empty() && self.remove.is_empty() {
            return Err(BodyError::bad("body", "no role to change"));
        }
        check::count("add", self.add.len(), ROLES_PER_MEMBER)?;
        check::count("remove", self.remove.len(), ROLES_PER_MEMBER)?;
        check::not_everyone("add", &self.add)?;
        check::not_everyone("remove", &self.remove)?;
        check::unique("add", &self.add)?;
        check::unique("remove", self.add.iter().chain(&self.remove))
    }
}

impl Validate for Kick {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("reason", self.reason.as_deref(), (0, REASON_MAX))
    }
}

impl Validate for BanMember {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("reason", self.reason.as_deref(), (0, REASON_MAX))?;
        check::range(
            "delete_messages_s",
            self.delete_messages_s,
            0,
            BAN_DELETE_WINDOW_MAX_MS / 1000,
        )
    }
}

impl Validate for Unban {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for Bans {
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, PAGE_SMALL)
    }
}

impl Validate for Timeout {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("reason", self.reason.as_deref(), (0, REASON_MAX))?;
        self.until.map_or(Ok(()), |u| check::json_safe("until", u))
    }
}
