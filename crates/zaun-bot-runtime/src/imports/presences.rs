//! `zaun:bot/presences` (1.1.0) → `presence.list` (specification §10.5), for a bot granted
//! `presence` (the capability that also gates `presence-updated` events).

use crate::prelude::*;

use crate::bindings::zaun::bot::presences::Host;
use crate::bindings::zaun::bot::types::Presence;
use crate::convert::inbound::event::presence;

impl State {
    fn presences(&mut self) -> Result<Vec<Presence>, HostError> {
        if !self.grants.capabilities.presence {
            return Err(self.refuse("presence"));
        }
        let answer = self.send("presence.list", None, &json!({}))?;
        Ok(answer.list_of("presences").iter().map(presence).collect())
    }
}

impl Host for State {
    fn get(&mut self, member_id: String) -> Result<Presence, HostError> {
        let found = self
            .presences()?
            .into_iter()
            .find(|p| p.member_id == member_id);
        Ok(found.unwrap_or(Presence {
            member_id,
            status: "offline".to_owned(),
            activity: None,
        }))
    }

    fn list(&mut self) -> Result<Vec<Presence>, HostError> {
        let mut all = self.presences()?;
        all.retain(|p| p.status != "offline");
        Ok(all)
    }
}
