//! State-free checks of the community commands.

use super::{Create, DescriptorPublish, Get, IconGet, Leave, ROTATIONS_PAGE, Rotations, Update};
use crate::command::{BodyError, Validate, check};
use crate::limits::{ICON_MAX, SLOWMODE_MAX_S};

impl Validate for Get {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for IconGet {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for Leave {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for Create {
    fn validate(&self) -> Result<(), BodyError> {
        self.profile.check()
    }
}

impl Validate for Rotations {
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, ROTATIONS_PAGE)?;
        self.after.map_or(Ok(()), |a| check::json_safe("after", a))
    }
}

impl Validate for Update {
    /// SPEC: "any of" is read as "at least one"; an empty update is a bad request.
    fn validate(&self) -> Result<(), BodyError> {
        if self.system_channel_id.is_keep() && self.default_slowmode_s.is_keep() {
            return Err(BodyError::bad("body", "no field to update"));
        }
        check::not_null("default_slowmode_s", &self.default_slowmode_s)?;
        check::set(&self.default_slowmode_s).map_or(Ok(()), |s| {
            check::range("default_slowmode_s", *s, 0, SLOWMODE_MAX_S)
        })
    }
}

impl Validate for DescriptorPublish {
    fn validate(&self) -> Result<(), BodyError> {
        let len = self.icon.as_ref().map_or(0, Vec::len);
        check::count("icon", len, ICON_MAX)
    }
}
