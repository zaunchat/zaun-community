//! The event cases `zaun:bot@0.5.0` added (§9.2): bans, voice states and invitations. Older
//! bots get these events as `other`, as before.

use crate::prelude::*;

use crate::bindings::zaun::bot::types::{
    Event, Invite, InviteUse, MemberBan, MemberUnban, VoiceStateChange,
};

/// The 0.5.0 case for the envelope `v` of type `kind`, if it has one.
pub(crate) fn event(v: &Value, kind: &str, body: &Value) -> Option<Event> {
    let by = v.opt_str("actor_id");
    Some(match kind {
        "member.banned" => Event::MemberBanned(MemberBan {
            member_id: body.str_of("member_id"),
            by,
            reason: body.opt_str("reason"),
        }),
        "member.unbanned" => Event::MemberUnbanned(MemberUnban {
            member_id: body.str_of("member_id"),
            by,
            reason: body.opt_str("reason"),
        }),
        "voice.joined" | "voice.updated" => {
            let p = body.get("participant").unwrap_or(&Value::Null);
            Event::VoiceStateUpdated(VoiceStateChange {
                member_id: p.str_of("member_id"),
                channel_id: body.opt_str("channel_id"),
                self_mute: p.bool_of("self_mute"),
                self_deaf: p.bool_of("self_deaf"),
                server_mute: p.bool_of("server_mute"),
                server_deaf: p.bool_of("server_deaf"),
            })
        }
        // A move is this leave, then a join of the new channel.
        "voice.left" => Event::VoiceStateUpdated(VoiceStateChange {
            member_id: body.str_of("member_id"),
            channel_id: None,
            self_mute: false,
            self_deaf: false,
            server_mute: false,
            server_deaf: false,
        }),
        "invite.created" => Event::InviteCreated(Invite {
            invite_id: body.str_of("invite_id"),
            channel_id: body.opt_str("channel_id"),
            by,
            max_uses: body.opt_u64("max_uses").and_then(|n| u32::try_from(n).ok()),
            expires_at: body.opt_u64("expires_at"),
        }),
        "invite.used" => Event::InviteUsed(InviteUse {
            invite_id: body.str_of("invite_id"),
            member_id: body.str_of("member_id"),
        }),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use serde_json::json;

    use super::super::event::event;
    use super::*;

    #[test]
    fn bans_voice_and_invites_have_cases_from_0_5_0() {
        let dms = HashSet::new();
        let banned = json!({"type": "member.banned", "actor_id": "MOD",
            "body": {"member_id": "M", "reason": "spam"}});
        assert!(matches!(event(&banned, &dms, true),
            Event::MemberBanned(b) if b.member_id == "M" && b.by.as_deref() == Some("MOD")
                && b.reason.as_deref() == Some("spam")));
        let unbanned = json!({"type": "member.unbanned", "actor_id": null,
            "body": {"member_id": "M"}});
        assert!(matches!(event(&unbanned, &dms, true),
            Event::MemberUnbanned(u) if u.member_id == "M" && u.by.is_none()));
        let joined = json!({"type": "voice.joined", "body": {"channel_id": "V",
            "participant": {"member_id": "M", "voice_session": "S", "self_mute": true,
                "self_deaf": false, "server_mute": false, "server_deaf": true, "can_speak": true}}});
        assert!(matches!(event(&joined, &dms, true),
            Event::VoiceStateUpdated(s) if s.member_id == "M" && s.channel_id.as_deref() == Some("V")
                && s.self_mute && s.server_deaf && !s.self_deaf));
        let left = json!({"type": "voice.left", "body": {"channel_id": "V", "member_id": "M",
            "voice_session": "S", "reason": "left"}});
        assert!(matches!(event(&left, &dms, true),
            Event::VoiceStateUpdated(s) if s.member_id == "M" && s.channel_id.is_none()));
        let created = json!({"type": "invite.created", "actor_id": "A",
            "body": {"invite_id": "I", "max_uses": 5}});
        assert!(matches!(event(&created, &dms, true),
            Event::InviteCreated(i) if i.invite_id == "I" && i.max_uses == Some(5)
                && i.by.as_deref() == Some("A") && i.expires_at.is_none()));
        let used = json!({"type": "invite.used", "body": {"invite_id": "I", "member_id": "M"}});
        assert!(matches!(event(&used, &dms, true),
            Event::InviteUsed(u) if u.invite_id == "I" && u.member_id == "M"));
        // Older bots get them as `other`, as before 0.5.0.
        for e in [banned, unbanned, joined, left, created, used] {
            assert!(matches!(event(&e, &dms, false), Event::Other(_)));
        }
    }

    #[test]
    fn an_edit_carries_its_text_before_for_0_5_0_bots_only() {
        let dms = HashSet::new();
        let edit = json!({"type": "message.updated", "channel_id": "C", "sequence": 3,
            "body": {"message_id": "M", "content": "new", "before": "old", "edited_at": 9}});
        assert!(matches!(event(&edit, &dms, true),
            Event::MessageUpdated(u) if u.before.as_deref() == Some("old")
                && u.message.content == "new"));
        assert!(matches!(event(&edit, &dms, false),
            Event::MessageUpdated(u) if u.before.is_none()));
    }
}
