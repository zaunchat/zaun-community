//! `interaction.create` (§8.14).

use serde::{Deserialize, Serialize};

use super::rules::{custom_id, options};
use crate::command::object::{InteractionType, OptionValue, SubmittedInput};
use crate::command::{BodyError, Validate, check};
use crate::ids::{InteractionId, MessageId};
use crate::limits::{MODAL_ITEMS, SELECT_OPTIONS, TEXT_INPUT_MAX};

/// `interaction.create` data, by type.
#[derive(Debug, Clone, PartialEq)]
pub enum CreateData {
    /// Types 2 and 4.
    Command {
        /// The command.
        command_id: crate::ids::CommandId,
        /// Values given (one `focused` for type 4).
        options: Vec<OptionValue>,
        /// `USER` / `MESSAGE` target, base64url.
        target_id: Option<String>,
    },
    /// Type 3.
    Component {
        /// The message holding the component.
        message_id: MessageId,
        /// The component.
        custom_id: String,
        /// Chosen values of a select.
        values: Vec<String>,
    },
    /// Type 5.
    Modal {
        /// The interaction that opened the modal.
        modal_id: InteractionId,
        /// The modal's `custom_id`.
        custom_id: String,
        /// The inputs.
        components: Vec<SubmittedInput>,
    },
}

/// `interaction.create`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "super::raw::RawCreate", into = "super::raw::RawCreate")]
pub struct Create {
    /// 2–5.
    pub kind: InteractionType,
    /// By type.
    pub data: CreateData,
}

/// `interaction.create` response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Created {
    /// The new interaction.
    pub interaction_id: InteractionId,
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
