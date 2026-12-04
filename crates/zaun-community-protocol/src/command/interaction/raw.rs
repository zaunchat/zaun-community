//! Wire forms of the interaction bodies whose `data` shape depends on `type`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Create, CreateData, Respond, ResponseData, ResponseType};
use crate::command::object::{InteractionType, MessageBody};
use crate::ids::InteractionId;

#[derive(Debug, Serialize, Deserialize)]
pub struct RawCreate {
    #[serde(rename = "type")]
    kind: InteractionType,
    data: Value,
}

#[derive(Deserialize)]
struct CommandData {
    command_id: crate::ids::CommandId,
    #[serde(default)]
    options: Vec<crate::command::object::OptionValue>,
    #[serde(default)]
    target_id: Option<String>,
}

#[derive(Deserialize)]
struct ComponentData {
    message_id: crate::ids::MessageId,
    custom_id: String,
    #[serde(default)]
    values: Vec<String>,
}

#[derive(Deserialize)]
struct ModalData {
    modal_id: InteractionId,
    custom_id: String,
    components: Vec<crate::command::object::SubmittedInput>,
}

fn from<T: for<'de> Deserialize<'de>>(v: Value) -> Result<T, String> {
    serde_json::from_value(v).map_err(|e| format!("data: {e}"))
}

impl TryFrom<RawCreate> for Create {
    type Error = String;
    fn try_from(raw: RawCreate) -> Result<Self, String> {
        let data = match raw.kind {
            InteractionType::ApplicationCommand | InteractionType::Autocomplete => {
                let d: CommandData = from(raw.data)?;
                CreateData::Command {
                    command_id: d.command_id,
                    options: d.options,
                    target_id: d.target_id,
                }
            }
            InteractionType::MessageComponent => {
                let d: ComponentData = from(raw.data)?;
                CreateData::Component {
                    message_id: d.message_id,
                    custom_id: d.custom_id,
                    values: d.values,
                }
            }
            InteractionType::ModalSubmit => {
                let d: ModalData = from(raw.data)?;
                CreateData::Modal {
                    modal_id: d.modal_id,
                    custom_id: d.custom_id,
                    components: d.components,
                }
            }
        };
        Ok(Self {
            kind: raw.kind,
            data,
        })
    }
}

impl From<Create> for RawCreate {
    fn from(c: Create) -> Self {
        let data = match c.data {
            CreateData::Command {
                command_id,
                options,
                target_id,
            } => {
                serde_json::json!({ "command_id": command_id, "options": options, "target_id": target_id })
            }
            CreateData::Component {
                message_id,
                custom_id,
                values,
            } => {
                serde_json::json!({ "message_id": message_id, "custom_id": custom_id, "values": values })
            }
            CreateData::Modal {
                modal_id,
                custom_id,
                components,
            } => {
                serde_json::json!({ "modal_id": modal_id, "custom_id": custom_id, "components": components })
            }
        };
        Self { kind: c.kind, data }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RawRespond {
    interaction_id: InteractionId,
    #[serde(rename = "type")]
    kind: ResponseType,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    data: Value,
}

#[derive(Deserialize)]
struct DeferredData {
    #[serde(default)]
    flags: Option<u32>,
}

#[derive(Deserialize)]
struct ChoicesData {
    choices: Vec<crate::command::object::Choice>,
}

#[derive(Deserialize)]
struct ModalBody {
    custom_id: String,
    title: String,
    components: Vec<crate::command::object::Component>,
}

impl TryFrom<RawRespond> for Respond {
    type Error = String;
    fn try_from(raw: RawRespond) -> Result<Self, String> {
        let empty = raw.data.is_null();
        let data = match raw.kind {
            ResponseType::ChannelMessage | ResponseType::UpdateMessage => {
                ResponseData::Message(Box::new(if empty {
                    MessageBody::default()
                } else {
                    from(raw.data)?
                }))
            }
            ResponseType::DeferredChannelMessage => {
                let d: DeferredData = if empty {
                    DeferredData { flags: None }
                } else {
                    from(raw.data)?
                };
                ResponseData::Deferred { flags: d.flags }
            }
            ResponseType::DeferredUpdateMessage => ResponseData::None,
            ResponseType::AutocompleteResult => ResponseData::Autocomplete {
                choices: from::<ChoicesData>(raw.data)?.choices,
            },
            ResponseType::Modal => {
                let m: ModalBody = from(raw.data)?;
                ResponseData::Modal {
                    custom_id: m.custom_id,
                    title: m.title,
                    components: m.components,
                }
            }
        };
        Ok(Self {
            interaction_id: raw.interaction_id,
            kind: raw.kind,
            data,
        })
    }
}

impl From<Respond> for RawRespond {
    fn from(r: Respond) -> Self {
        let data = match r.data {
            ResponseData::Message(body) => serde_json::to_value(body).unwrap_or(Value::Null),
            ResponseData::Deferred { flags } => serde_json::json!({ "flags": flags }),
            ResponseData::None => Value::Null,
            ResponseData::Autocomplete { choices } => serde_json::json!({ "choices": choices }),
            ResponseData::Modal {
                custom_id,
                title,
                components,
            } => {
                serde_json::json!({ "custom_id": custom_id, "title": title, "components": components })
            }
        };
        Self {
            interaction_id: r.interaction_id,
            kind: r.kind,
            data,
        }
    }
}
