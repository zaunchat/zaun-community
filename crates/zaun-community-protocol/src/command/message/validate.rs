//! State-free checks of the message and reaction commands.

use super::{Delete, Edit, History, ReactionAdd, ReactionRemove, Send};
use crate::command::{BodyError, Validate, check};
use crate::limits::{ATTACHMENTS_PER_MESSAGE, MESSAGE_CONTENT, PAGE_SMALL, REASON_MAX};

impl Validate for Send {
    fn validate(&self) -> Result<(), BodyError> {
        check::text("content", &self.content, MESSAGE_CONTENT)?;
        if let Some(mentions) = &self.mentions {
            mentions.check()?;
        }
        check::count(
            "attachments",
            self.attachments.len(),
            ATTACHMENTS_PER_MESSAGE,
        )?;
        check::unique("attachments", &self.attachments)
    }
}

impl Validate for Edit {
    fn validate(&self) -> Result<(), BodyError> {
        check::text("content", &self.content, MESSAGE_CONTENT)
    }
}

impl Validate for Delete {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("reason", self.reason.as_deref(), (0, REASON_MAX))
    }
}

impl Validate for History {
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, PAGE_SMALL)?;
        if let Some(before) = self.before {
            check::json_safe("before", before)?;
        }
        if let Some(after) = self.after {
            check::json_safe("after", after)?;
        }
        match (self.after, self.before) {
            (Some(after), Some(before)) if after >= before => {
                Err(BodyError::bad("after", "must be below before"))
            }
            _ => Ok(()),
        }
    }
}

impl Validate for ReactionAdd {
    fn validate(&self) -> Result<(), BodyError> {
        check::emoji("emoji", &self.emoji)
    }
}

impl Validate for ReactionRemove {
    fn validate(&self) -> Result<(), BodyError> {
        check::emoji("emoji", &self.emoji)
    }
}
