//! `zaun:bot/community-settings` (1.1.0) → `community.get` and `community.update` on the bot's
//! connection (specification §8.1): any member reads, `MANAGE_COMMUNITY` changes the system
//! channel and default slowmode. The name, description and icon come from the owner's signed
//! descriptor, which the host decodes; `review_failure` is the owner's alone.

use crate::prelude::*;

use super::roles::patch;
use crate::bindings::zaun::bot::community_settings::{CommunityEdit, CommunityInfo, Host};
use crate::convert::inbound::objects::ids;
use crate::convert::kind_in;

impl State {
    fn info(&self) -> Result<CommunityInfo, HostError> {
        let v = self.send("community.get", None, &json!({}))?;
        let profile = v.get("profile").unwrap_or(&Value::Null);
        Ok(CommunityInfo {
            community_id: v.str_of("community_id"),
            name: v.str_of("name"),
            description: v.opt_str("description"),
            icon: v.opt_str("icon"),
            languages: ids(&v, "languages"),
            categories: ids(&v, "categories"),
            rules: ids(&v, "rules"),
            owner_id: v.str_of("owner_id"),
            member_count: u32::try_from(v.u64_of("member_count")).unwrap_or(u32::MAX),
            system_channel_id: profile.opt_str("system_channel_id"),
            default_slowmode_s: u32::try_from(profile.u64_of("default_slowmode_s"))
                .unwrap_or_default(),
            review_failure: match kind_in(profile.get("review_failure")) {
                s if s.is_empty() => "open".to_owned(),
                s => s,
            },
        })
    }
}

impl Host for State {
    fn get(&mut self) -> Result<CommunityInfo, HostError> {
        self.info()
    }

    fn edit(&mut self, e: CommunityEdit) -> Result<CommunityInfo, HostError> {
        let body = Obj::new().opt("default_slowmode_s", e.default_slowmode_s);
        let body = patch(body, "system_channel_id", e.system_channel_id);
        self.send("community.update", None, &Value::from(body))?;
        self.info()
    }
}
