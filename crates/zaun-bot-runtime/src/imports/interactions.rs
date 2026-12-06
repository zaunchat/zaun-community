//! `zaun:bot/interactions` and `zaun:bot/commands` → `interaction.*`, `command.set`.
//!
//! Auto-defer: when the watchdog has already sent a deferred response for the interaction
//! being handled (ephemeral for a command or modal submit, `DEFERRED_UPDATE_MESSAGE` for a
//! component), a later response keeps what the bot meant to be private private:
//! - `message` after a component's deferral is a follow-up with the bot's own flags;
//! - `message` after a command's ephemeral deferral is an `interaction.original.edit` when it
//!   is ephemeral, otherwise a follow-up, after which the ephemeral loading message is deleted;
//! - `update-message` is `interaction.original.edit`;
//! - a deferred response is a no-op, and a `modal` is refused (`CONFLICT`, detail
//!   `deferred`), since a modal must be the first response.

use serde_json::{Value, json};

use super::message_id;
use crate::bindings::zaun::bot::types::{
    ApplicationCommand, HostError, MessageBody, MessageFlags, RegisteredCommand, Response,
};
use crate::bindings::zaun::bot::{commands, interactions};
use crate::convert::Read;
use crate::convert::out_command::command;
use crate::convert::out_component::modal;
use crate::convert::out_message::{body, edit_body};
use crate::link::host_error;
use crate::state::State;

/// The `interaction.respond` type and `data` of a response.
pub(crate) fn response(r: &Response) -> (u8, Option<Value>) {
    match r {
        Response::Message(b) => (4, Some(body(b).into())),
        Response::DeferredMessage(ephemeral) => (5, ephemeral.then(|| json!({ "flags": 64 }))),
        Response::DeferredUpdate => (6, None),
        Response::UpdateMessage(b) => (7, Some(edit_body(b).into())),
        Response::Modal(m) => (9, Some(modal(m))),
    }
}

fn with_id(b: &MessageBody, id: &str) -> Value {
    body(b).set("interaction_id", id).into()
}

/// An edit of the interaction's message.
fn edit_with_id(b: &MessageBody, id: &str) -> Value {
    edit_body(b).set("interaction_id", id).into()
}

impl interactions::Host for State {
    fn respond(
        &mut self,
        interaction_id: String,
        r: Response,
    ) -> Result<Option<String>, HostError> {
        let guards = std::sync::Arc::clone(&self.guards);
        // Held across the answer, so the watchdog cannot defer while it is on its way.
        let _answering = guards
            .answering
            .lock()
            .map_err(|_| host_error("INTERNAL", None))?;
        let deferred = guards
            .map
            .lock()
            .map_err(|_| host_error("INTERNAL", None))?
            .get(&interaction_id)
            .filter(|g| g.deferred)
            .map(|g| g.component);
        if let Some(component) = deferred {
            return match &r {
                Response::Message(b) if component => {
                    let answer =
                        self.send("interaction.followup", None, &with_id(b, &interaction_id))?;
                    Ok(message_id(&answer))
                }
                Response::Message(b) if b.flags.contains(MessageFlags::EPHEMERAL) => self
                    .send(
                        "interaction.original.edit",
                        None,
                        &with_id(b, &interaction_id),
                    )
                    .map(|_| None),
                Response::Message(b) => {
                    let answer =
                        self.send("interaction.followup", None, &with_id(b, &interaction_id))?;
                    let gone = json!({ "interaction_id": interaction_id });
                    // The answer is posted: a failed delete must not make the bot resend it.
                    let _ = self.send("interaction.original.delete", None, &gone);
                    Ok(message_id(&answer))
                }
                Response::UpdateMessage(b) => self
                    .send(
                        "interaction.original.edit",
                        None,
                        &edit_with_id(b, &interaction_id),
                    )
                    .map(|_| None),
                Response::DeferredMessage(_) | Response::DeferredUpdate => Ok(None),
                Response::Modal(_) => Err(host_error("CONFLICT", Some("deferred"))),
            };
        }
        let (kind, data) = response(&r);
        let mut request = json!({ "interaction_id": interaction_id, "type": kind });
        if let Some(d) = data {
            request["data"] = d;
        }
        let answer = self.send("interaction.respond", None, &request)?;
        if let Ok(mut all) = guards.map.lock()
            && let Some(g) = all.get_mut(&interaction_id)
        {
            g.responded = true;
        }
        Ok(message_id(&answer))
    }

    fn followup(
        &mut self,
        interaction_id: String,
        b: MessageBody,
    ) -> Result<Option<String>, HostError> {
        let answer = self.send("interaction.followup", None, &with_id(&b, &interaction_id))?;
        Ok(message_id(&answer))
    }

    fn edit_original(&mut self, interaction_id: String, b: MessageBody) -> Result<(), HostError> {
        self.send(
            "interaction.original.edit",
            None,
            &edit_with_id(&b, &interaction_id),
        )
        .map(drop)
    }

    fn delete_original(&mut self, interaction_id: String) -> Result<(), HostError> {
        self.send(
            "interaction.original.delete",
            None,
            &json!({ "interaction_id": interaction_id }),
        )
        .map(drop)
    }
}

/// `command.set` with WIT commands; the registered ids it answers with.
pub(crate) fn set_commands(
    state: &State,
    list: &[ApplicationCommand],
) -> Result<Vec<RegisteredCommand>, HostError> {
    let request = json!({ "commands": list.iter().map(command).collect::<Vec<_>>() });
    let answer = state.send("command.set", None, &request)?;
    let registered = answer
        .list_of("commands")
        .iter()
        .map(|c| RegisteredCommand {
            command_id: c.str_of("command_id"),
            kind: match c.u64_of("type") {
                2 => crate::bindings::zaun::bot::types::CommandKind::User,
                3 => crate::bindings::zaun::bot::types::CommandKind::Message,
                _ => crate::bindings::zaun::bot::types::CommandKind::ChatInput,
            },
            name: c.str_of("name"),
        })
        .collect();
    Ok(registered)
}

impl commands::Host for State {
    fn set(&mut self, list: Vec<ApplicationCommand>) -> Result<Vec<RegisteredCommand>, HostError> {
        set_commands(self, &list)
    }
}
