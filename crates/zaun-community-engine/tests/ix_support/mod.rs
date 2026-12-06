//! Interaction tests: a community whose first member is marked an external bot directly in
//! `host.db` (independent of the `bot.*` handlers), and short helpers.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::ids::{BotId, ChannelId};

use crate::support::{Client, Fixture, Net, code, community, ok};

/// The community, the bot (member 0) and a person (member 1).
pub struct World {
    pub net: Net,
    pub fx: Fixture,
    pub bot_id: BotId,
}

impl World {
    pub fn new() -> Self {
        Self::on(Net::new())
    }

    /// The same world on a host with voice channels.
    pub fn with_voice() -> Self {
        Self::on(Net::with_config(zaun_community_engine::EngineConfig {
            creation: zaun_community_engine::CreationPolicy::Open,
            voice: Some(zaun_community_engine::VoiceConfig::default()),
            ..zaun_community_engine::EngineConfig::default()
        }))
    }

    /// The same world on a host with bots on (the default ceiling).
    pub fn with_bots() -> Self {
        Self::on(Net::with_config(zaun_community_engine::EngineConfig {
            creation: zaun_community_engine::CreationPolicy::Open,
            bots: Some(zaun_community_engine::bot_policy::BotPolicy::default()),
            ..zaun_community_engine::EngineConfig::default()
        }))
    }

    fn on(mut net: Net) -> Self {
        let fx = community(&mut net, "ix", 2);
        let bot_id = BotId::random().unwrap();
        let db = rusqlite::Connection::open(&net.path).unwrap();
        let c = fx.genesis.community_id;
        let m = fx.members[0].member.unwrap();
        db.execute(
            "UPDATE members SET bot_id = ?3 WHERE community_id = ?1 AND member_id = ?2",
            rusqlite::params![c.as_bytes(), m.as_bytes(), bot_id.as_bytes()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO bots (community_id, bot_id, member_id, kind, app_id, name, version, signed, \
             grants, state, installed_at, updated_at, granted_at) VALUES \
             (?1, ?2, ?3, 'external', 'org.example.test', 'Test', '', 0, \
             '{\"permissions\":\"0\",\"capabilities\":{}}', 'enabled', 0, 0, 0)",
            rusqlite::params![c.as_bytes(), bot_id.as_bytes(), m.as_bytes()],
        )
        .unwrap();
        Self { net, fx, bot_id }
    }

    pub fn general(&self) -> ChannelId {
        self.fx.general
    }

    /// The bot's client.
    pub fn bot(&mut self) -> &mut Client {
        &mut self.fx.members[0]
    }

    /// Runs `kind` as member `who` (0 bot, 1 person, 2 owner) in the general channel.
    pub fn call(&mut self, who: usize, kind: &str, body: Value) -> Value {
        let ch = Some(self.fx.general);
        let client = match who {
            0 | 1 => &mut self.fx.members[who],
            _ => &mut self.fx.owner,
        };
        client.call(&mut self.net, kind, ch, body)
    }

    /// Sets the bot's commands; returns them with ids.
    pub fn set_commands(&mut self, commands: Value) -> Vec<Value> {
        let body = ok(&self.call(0, "command.set", json!({ "commands": commands })));
        body["commands"].as_array().unwrap().clone()
    }

    /// The last event of `kind` member `who` received.
    pub fn last(&self, who: usize, kind: &str) -> Option<Value> {
        let client = match who {
            0 | 1 => &self.fx.members[who],
            _ => &self.fx.owner,
        };
        client.events_of(kind).pop()
    }

    /// Pulls everything every client received.
    pub fn pull(&mut self) {
        for m in &mut self.fx.members {
            m.pull(&mut self.net);
        }
        self.fx.owner.pull(&mut self.net);
    }

    /// Invokes command `id` as `who` with `options`; returns the interaction id.
    pub fn invoke(&mut self, who: usize, id: &Value, options: Value) -> String {
        let body = json!({ "type": 2, "data": { "command_id": id, "options": options } });
        let resp = ok(&self.call(who, "interaction.create", body));
        self.pull();
        resp["interaction_id"].as_str().unwrap().to_owned()
    }

    /// The bot's answer to interaction `id`.
    pub fn respond(&mut self, id: &str, kind: u8, data: Value) -> Value {
        let resp = self.call(
            0,
            "interaction.respond",
            json!({ "interaction_id": id, "type": kind, "data": data }),
        );
        self.pull();
        resp
    }
}

/// The error code of `resp`.
pub fn err(resp: &Value) -> String {
    code(resp)
}
