//! Interactions of type 5: a submitted modal, checked against the modal the bot opened
//! (§8.14). Text inputs and checkboxes answer in `value` (a checkbox `"true"`/`"false"`);
//! selects, radio and checkbox groups in `values`; a file upload in `values` as attachment
//! ids, described in `resolved.attachments`.

use serde::{Deserialize, Serialize};
use zaun_community_protocol::command::object::{
    Component, InteractionData, SubmittedInput, modal_inputs,
};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::ids::InteractionId;

use crate::repo::interactions;
use crate::service::interactions::create::Prepared;
use crate::service::interactions::entities::Lookup;
use crate::service::interactions::select;
use crate::service::interactions::shared::invalid_state;
use crate::service::{Actor, ChannelView, Ctx, ServiceError};

/// A modal as stored on the interaction that opened it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct StoredModal {
    pub custom_id: String,
    pub title: String,
    pub components: Vec<Component>,
}

fn bad() -> ServiceError {
    ErrorBody::bad_request(Some("data.components")).into()
}

/// Checks one input's answer (`None` when the invoker left it out).
fn answer(
    lookup: &mut Lookup<'_, '_>,
    view: &ChannelView,
    input: &Component,
    got: Option<&SubmittedInput>,
) -> Result<(), ServiceError> {
    let value = got.and_then(|g| g.value.as_deref()).unwrap_or_default();
    let values: &[String] = got.map_or(&[], |g| &g.values);
    let check = |ok: bool| if ok { Ok(()) } else { Err(bad()) };
    match input {
        Component::TextInput(t) => {
            let n = u32::try_from(value.chars().count()).unwrap_or(u32::MAX);
            if n == 0 {
                return check(!t.required.unwrap_or(true) && values.is_empty());
            }
            check(
                values.is_empty()
                    && n >= t.min_length.unwrap_or(0)
                    && n <= t.max_length.unwrap_or(4_000),
            )
        }
        Component::StringSelect(s) if values.is_empty() => check(!s.required.unwrap_or(true)),
        Component::UserSelect(s)
        | Component::RoleSelect(s)
        | Component::MentionableSelect(s)
        | Component::ChannelSelect(s)
            if values.is_empty() =>
        {
            check(!s.required.unwrap_or(true))
        }
        Component::StringSelect(_)
        | Component::UserSelect(_)
        | Component::RoleSelect(_)
        | Component::MentionableSelect(_)
        | Component::ChannelSelect(_) => select::values(lookup, input, values),
        Component::RadioGroup(r) => {
            let chosen = values
                .iter()
                .all(|v| r.options.iter().any(|o| &o.value == v));
            check(chosen && values.len() <= 1 && (values.len() == 1 || !r.required.unwrap_or(true)))
        }
        Component::CheckboxGroup(g) => {
            let chosen = values
                .iter()
                .all(|v| g.options.iter().any(|o| &o.value == v));
            let n = u32::try_from(values.len()).unwrap_or(u32::MAX);
            let max = g
                .max_values
                .unwrap_or(u32::try_from(g.options.len()).unwrap_or(u32::MAX));
            let required = g.required.unwrap_or(true) && n == 0;
            check(chosen && !required && n >= g.min_values.unwrap_or(0) && n <= max)
        }
        Component::Checkbox(_) => {
            check(values.is_empty() && matches!(value, "" | "true" | "false"))
        }
        Component::FileUpload(f) => {
            if values.is_empty() {
                return check(!f.required.unwrap_or(true));
            }
            let n = u32::try_from(values.len()).unwrap_or(u32::MAX);
            check(n >= f.min_values.unwrap_or(1) && n <= f.max_values.unwrap_or(1))?;
            values
                .iter()
                .try_for_each(|v| lookup.attachment(v, view, "data.components").map(|_| ()))
        }
        _ => Err(bad()),
    }
}

/// A modal submission: `modal_id` names a modal this invoker was shown, still open; it can be
/// submitted once.
pub(crate) fn modal(
    ctx: &Ctx<'_>,
    invoker: &Actor,
    view: &ChannelView,
    modal_id: InteractionId,
    custom_id: &str,
    submitted: &[SubmittedInput],
) -> Result<Prepared, ServiceError> {
    let c = invoker.community;
    let mut row = interactions::get(ctx.tx, c, modal_id)?
        .filter(|r| r.invoker == invoker.id() && r.channel_id == view.id())
        .ok_or_else(ErrorBody::not_found)?;
    let text = match &row.modal {
        Some(t) if ctx.now_ms < row.expires_at => t.clone(),
        _ => return Err(invalid_state()),
    };
    let stored: StoredModal =
        serde_json::from_str(&text).map_err(|e| ServiceError::Internal(e.to_string()))?;
    if stored.custom_id != custom_id {
        return Err(ErrorBody::bad_request(Some("data.custom_id")).into());
    }
    let inputs = modal_inputs(&stored.components);
    if submitted.iter().any(|s| {
        !inputs
            .iter()
            .any(|i| i.custom_id() == Some(s.custom_id.as_str()))
    }) {
        return Err(bad());
    }
    let mut lookup = Lookup::new(ctx, invoker);
    // What the bot gets is built from the modal it opened: every input in its order, with
    // the type and id the modal gave it and the invoker's answer, never ids or fields the
    // invoker made up.
    let mut answers = Vec::with_capacity(inputs.len());
    for input in &inputs {
        let got = submitted
            .iter()
            .find(|s| input.custom_id() == Some(s.custom_id.as_str()));
        answer(&mut lookup, view, input, got)?;
        answers.push(SubmittedInput {
            kind: Some(input.kind()),
            id: input.id(),
            custom_id: input.custom_id().unwrap_or_default().to_owned(),
            value: got.and_then(|g| g.value.clone()),
            values: got.map(|g| g.values.clone()).unwrap_or_default(),
        });
    }
    let bot = interactions::bot(ctx.tx, c, row.bot_id)?.ok_or_else(ErrorBody::not_found)?;
    row.modal = None;
    interactions::save(ctx.tx, c, &row)?;
    Ok(Prepared {
        data: InteractionData::Modal {
            custom_id: custom_id.to_owned(),
            components: answers,
            resolved: lookup.resolved,
        },
        bot,
        name: None,
        message: None,
        message_id: row.message_id,
    })
}
