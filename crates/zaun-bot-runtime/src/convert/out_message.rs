//! Outgoing message bodies, embeds, mentions and flags (§8.5, §8.14).

use serde_json::Value;

use super::Obj;
use super::out_component::component;
use crate::bindings::zaun::bot::types::{Embed, Mentions, MessageBody, MessageFlags};

/// Discord's flag values (§8.14).
pub(crate) fn flags(f: MessageFlags) -> u32 {
    let mut bits = 0;
    if f.contains(MessageFlags::SUPPRESS_EMBEDS) {
        bits |= 4;
    }
    if f.contains(MessageFlags::EPHEMERAL) {
        bits |= 64;
    }
    if f.contains(MessageFlags::SUPPRESS_NOTIFICATIONS) {
        bits |= 4_096;
    }
    if f.contains(MessageFlags::COMPONENTS_V2) {
        bits |= 32_768;
    }
    bits
}

pub(crate) fn mentions(m: &Mentions) -> Value {
    serde_json::json!({ "everyone": m.everyone, "members": m.members, "roles": m.roles })
}

pub(crate) fn embed(e: &Embed) -> Value {
    let author = e.author.as_ref().map(|a| {
        Value::from(
            Obj::new()
                .set("name", a.name.clone())
                .opt("url", a.url.clone())
                .opt("icon", a.icon.clone()),
        )
    });
    let footer = e.footer.as_ref().map(|f| {
        Value::from(
            Obj::new()
                .set("text", f.text.clone())
                .opt("icon", f.icon.clone()),
        )
    });
    let fields = e
        .fields
        .iter()
        .map(|f| {
            Obj::new()
                .set("name", f.name.clone())
                .set("value", f.value.clone())
                .flag("inline", f.inline)
                .into()
        })
        .collect();
    Obj::new()
        .opt("title", e.title.clone())
        .opt("description", e.description.clone())
        .opt("url", e.url.clone())
        .opt("color", e.color)
        .opt("timestamp", e.timestamp)
        .opt("author", author)
        .opt("footer", footer)
        .opt("image", e.image.clone())
        .opt("thumbnail", e.thumbnail.clone())
        .list("fields", fields)
        .into()
}

/// The fields of a message body, ready to merge into a command body. `content` is always
/// present (`message.send` requires it; empty beside embeds, components or attachments).
pub(crate) fn body(b: &MessageBody) -> Obj {
    Obj::new()
        .set("content", b.content.clone().unwrap_or_default())
        .list("embeds", b.embeds.iter().map(embed).collect())
        .list("components", b.components.iter().map(component).collect())
        .list(
            "attachments",
            b.attachments.iter().cloned().map(Value::from).collect(),
        )
        .opt("mentions", b.mentions.as_ref().map(mentions))
        .opt("flags", Some(flags(b.flags)).filter(|f| *f != 0))
}

/// The fields of an edit (`message.edit`, `interaction.original.edit`, `UPDATE_MESSAGE`): as
/// [`body`], but `embeds` and `components` are always sent, so an empty list clears them. A
/// `message-body` cannot leave a list out, and an edit replaces the message (zaun-bot's
/// `update_message`, `edit_original`); `content` and `mentions` left out stay as they were,
/// and the message keeps its attachments.
pub(crate) fn edit_body(b: &MessageBody) -> Obj {
    body(b)
        .set("embeds", b.embeds.iter().map(embed).collect::<Vec<_>>())
        .set(
            "components",
            b.components.iter().map(component).collect::<Vec<_>>(),
        )
}
