//! Incoming community objects: members, roles, channels, attachments, embeds, mentions.

use crate::prelude::*;

use crate::bindings::zaun::bot::types::{
    Attachment, Channel, Embed, EmbedAuthor, EmbedField, EmbedFooter, Member, Mentions, Retention,
    Role,
};
use crate::convert::kind_in;

pub(crate) fn ids(v: &Value, key: &str) -> Vec<String> {
    v.list_of(key)
        .iter()
        .filter_map(|x| x.as_str().map(str::to_owned))
        .collect()
}

fn u32_of(v: &Value, key: &str) -> Option<u32> {
    v.opt_u64(key).and_then(|n| u32::try_from(n).ok())
}

pub(crate) fn member(v: &Value) -> Member {
    Member {
        member_id: v.str_of("member_id"),
        display_name: v.str_of("display_name"),
        role_ids: ids(v, "role_ids"),
        joined_at: v.u64_of("joined_at"),
        bot_id: v.opt_str("bot_id"),
        voice_channel: v.opt_str("voice_channel_id"),
        status_text: v.opt_str("status_text"),
        status_emoji: v.opt_str("status_emoji"),
    }
}

pub(crate) fn role(v: &Value) -> Role {
    Role {
        role_id: v.str_of("role_id"),
        name: v.str_of("name"),
        color: u32_of(v, "color"),
        position: u32_of(v, "position").unwrap_or_default(),
        permissions: v.u64_of("permissions"),
        managed_by: v.opt_str("managed_by"),
    }
}

pub(crate) fn channel(v: &Value) -> Channel {
    Channel {
        channel_id: v.str_of("channel_id"),
        name: v.str_of("name"),
        kind: kind_in(v.get("kind")),
        topic: v.opt_str("topic"),
        parent_id: v.opt_str("parent_id"),
        position: u32_of(v, "position").unwrap_or_default(),
        participants: ids(v, "participants"),
        retention: retention(v.get("retention")),
    }
}

/// A channel's `retention`, when it has a limit.
fn retention(v: Option<&Value>) -> Option<Retention> {
    let v = v.filter(|r| r.is_object())?;
    let limit = |k: &str| v.get(k).and_then(Value::as_u64);
    let r = Retention {
        max_age_s: limit("max_age_s"),
        max_count: limit("max_count"),
    };
    (r.max_age_s.is_some() || r.max_count.is_some()).then_some(r)
}

pub(crate) fn attachment(v: &Value) -> Attachment {
    Attachment {
        attachment_id: v.str_of("attachment_id"),
        name: v.str_of("name"),
        size: v.u64_of("size"),
        mime: v.str_of("mime"),
        sha3_256: v.str_of("sha3_256"),
    }
}

pub(crate) fn mentions(v: Option<&Value>) -> Mentions {
    let Some(v) = v else {
        return Mentions {
            everyone: false,
            members: Vec::new(),
            roles: Vec::new(),
        };
    };
    Mentions {
        everyone: v.bool_of("everyone"),
        members: ids(v, "members"),
        roles: ids(v, "roles"),
    }
}

pub(crate) fn embed(v: &Value) -> Embed {
    Embed {
        title: v.opt_str("title"),
        description: v.opt_str("description"),
        url: v.opt_str("url"),
        color: u32_of(v, "color"),
        timestamp: v.opt_u64("timestamp"),
        author: v.get("author").map(|a| EmbedAuthor {
            name: a.str_of("name"),
            url: a.opt_str("url"),
            icon: a.opt_str("icon"),
        }),
        footer: v.get("footer").map(|f| EmbedFooter {
            text: f.str_of("text"),
            icon: f.opt_str("icon"),
        }),
        image: v.opt_str("image"),
        thumbnail: v.opt_str("thumbnail"),
        fields: v
            .list_of("fields")
            .iter()
            .map(|f| EmbedField {
                name: f.str_of("name"),
                value: f.str_of("value"),
                inline: f.bool_of("inline"),
            })
            .collect(),
    }
}
