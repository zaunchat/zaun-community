//! `zaun:bot/invites` (1.1.0) → `invite.create`, `invite.list`, `invite.revoke` and
//! `invite.uses` on the bot's connection: the engine checks `CREATE_INVITES` and
//! `MANAGE_INVITES` and audits as for any member (specification §8.6).

use crate::prelude::*;

use crate::bindings::zaun::bot::invites::{
    CreatedInvite, Host, InviteDetails, InviteMember, NewInvite,
};
use crate::convert::kind_in;

/// `max_uses` on the wire: 0 means unlimited.
fn uses_cap(v: &Value) -> Option<u32> {
    v.opt_u64("max_uses")
        .filter(|n| *n > 0)
        .and_then(|n| u32::try_from(n).ok())
}

fn details(v: &Value) -> InviteDetails {
    InviteDetails {
        invite_id: v.str_of("invite_id"),
        creator_id: v.str_of("creator_id"),
        uses: u32::try_from(v.u64_of("uses")).unwrap_or(u32::MAX),
        max_uses: uses_cap(v),
        expires_at: v.opt_u64("expires_at"),
        channel_id: v.opt_str("channel_id"),
        requires_approval: v.bool_of("requires_approval"),
    }
}

impl Host for State {
    fn create(&mut self, i: NewInvite) -> Result<CreatedInvite, HostError> {
        let body = Obj::new()
            .opt("channel_id", i.channel_id)
            .set("max_uses", i.max_uses.unwrap_or(0))
            .opt("expires_in_s", i.max_age_s);
        let answer = self.send("invite.create", None, &Value::from(body))?;
        Ok(CreatedInvite {
            invite_id: answer.str_of("invite_id"),
            link: answer.str_of("link"),
            max_uses: uses_cap(&answer),
            expires_at: answer.opt_u64("expires_at"),
        })
    }

    fn list(&mut self, after: Option<String>, limit: u32) -> Result<Vec<InviteDetails>, HostError> {
        let body = Obj::new()
            .opt("after", after)
            .set("limit", limit.clamp(1, 100));
        let answer = self.send("invite.list", None, &Value::from(body))?;
        Ok(answer.list_of("invites").iter().map(details).collect())
    }

    fn revoke(&mut self, invite_id: String) -> Result<(), HostError> {
        self.send("invite.revoke", None, &json!({ "invite_id": invite_id }))
            .map(drop)
    }

    fn uses(
        &mut self,
        invite_id: String,
        after: Option<String>,
        limit: u32,
    ) -> Result<Vec<InviteMember>, HostError> {
        let body = Obj::new()
            .set("invite_id", invite_id)
            .opt("after", after)
            .set("limit", limit.clamp(1, 100));
        let answer = self.send("invite.uses", None, &Value::from(body))?;
        Ok(answer
            .list_of("members")
            .iter()
            .map(|m| InviteMember {
                member_id: m.str_of("member_id"),
                joined_at: m.u64_of("joined_at"),
                state: kind_in(m.get("state")),
            })
            .collect())
    }
}
