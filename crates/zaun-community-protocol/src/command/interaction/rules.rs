//! State-free checks shared by the interaction commands.

use super::respond::ResponseType;
use crate::command::object::{OptionValue, OptionValueKind};
use crate::command::{BodyError, check};
use crate::limits::{APP_COMMAND_OPTIONS, COMPONENT_CUSTOM_ID};

impl From<ResponseType> for u8 {
    fn from(t: ResponseType) -> Self {
        t as Self + 4
    }
}

pub(super) fn custom_id(value: &str) -> Result<(), BodyError> {
    let (min, max) = COMPONENT_CUSTOM_ID;
    if value.len() > max {
        return Err(BodyError::too_large("data.custom_id", max));
    }
    if value.len() < min {
        return Err(BodyError::bad("data.custom_id", "is empty"));
    }
    Ok(())
}

/// Option values: ≤ 25 per level with distinct names, strings ≤ 6 000, at most one focused
/// overall.
pub(super) fn options(list: &[OptionValue], focused: &mut usize) -> Result<(), BodyError> {
    check::count("data.options", list.len(), APP_COMMAND_OPTIONS)?;
    check::unique("data.options.name", list.iter().map(|o| &o.name))?;
    for o in list {
        *focused += usize::from(o.focused);
        if let Some(OptionValueKind::String(s)) = &o.value {
            check::text("data.options.value", s, (0, 6_000))?;
        }
        options(&o.options, focused)?;
    }
    Ok(())
}
