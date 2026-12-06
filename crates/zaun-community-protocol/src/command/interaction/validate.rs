//! State-free checks of the interaction commands (§8.14).

use super::{
    Create, CreateData, Followup, OriginalDelete, OriginalEdit, Respond, ResponseData, ResponseType,
};
use crate::command::object::{
    InteractionType, OptionValue, OptionValueKind, check_answer_choice, check_modal, flags,
};
use crate::command::{BodyError, Validate, check};
use crate::limits::{
    APP_COMMAND_OPTIONS, AUTOCOMPLETE_CHOICES, COMPONENT_CUSTOM_ID, MODAL_ITEMS, SELECT_OPTIONS,
    TEXT_INPUT_MAX,
};

fn custom_id(value: &str) -> Result<(), BodyError> {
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
fn options(list: &[OptionValue], focused: &mut usize) -> Result<(), BodyError> {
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

impl Validate for Create {
    fn validate(&self) -> Result<(), BodyError> {
        match (&self.data, self.kind) {
            (CreateData::Command { options: list, .. }, kind) => {
                let mut focused = 0;
                options(list, &mut focused)?;
                let want = usize::from(kind == InteractionType::Autocomplete);
                if focused != want {
                    return Err(BodyError::bad(
                        "data.options",
                        "exactly one focused option for autocomplete, none otherwise",
                    ));
                }
                Ok(())
            }
            (
                CreateData::Component {
                    custom_id: id,
                    values,
                    ..
                },
                _,
            ) => {
                custom_id(id)?;
                check::count("data.values", values.len(), SELECT_OPTIONS)?;
                check::unique("data.values", values)
            }
            (
                CreateData::Modal {
                    custom_id: id,
                    components,
                    ..
                },
                _,
            ) => {
                custom_id(id)?;
                check::count("data.components", components.len(), MODAL_ITEMS.1)?;
                check::unique(
                    "data.components.custom_id",
                    components.iter().map(|c| &c.custom_id),
                )?;
                for c in components {
                    custom_id(&c.custom_id)?;
                    check::opt_text(
                        "data.components.value",
                        c.value.as_deref(),
                        (0, TEXT_INPUT_MAX as usize),
                    )?;
                    check::count("data.components.values", c.values.len(), SELECT_OPTIONS)?;
                    check::unique("data.components.values", &c.values)?;
                }
                Ok(())
            }
        }
    }
}

impl Validate for Respond {
    fn validate(&self) -> Result<(), BodyError> {
        match &self.data {
            ResponseData::Message(body) => body.check(self.kind == ResponseType::ChannelMessage),
            ResponseData::Deferred { flags: f } => match f.unwrap_or(0) & !flags::EPHEMERAL {
                0 => Ok(()),
                _ => Err(BodyError::bad(
                    "data.flags",
                    "only EPHEMERAL on a deferred response",
                )),
            },
            ResponseData::None => Ok(()),
            ResponseData::Autocomplete { choices } => {
                check::count("data.choices", choices.len(), AUTOCOMPLETE_CHOICES)?;
                choices.iter().try_for_each(check_answer_choice)
            }
            ResponseData::Modal {
                custom_id: id,
                title,
                components,
            } => check_modal(id, title, components),
        }
    }
}

impl Validate for Followup {
    fn validate(&self) -> Result<(), BodyError> {
        self.body.check(true)
    }
}

impl Validate for OriginalEdit {
    fn validate(&self) -> Result<(), BodyError> {
        self.body.check(false)
    }
}

impl Validate for OriginalDelete {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
