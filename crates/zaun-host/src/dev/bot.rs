//! The bot under development: installed with everything it asks for granted, reloaded as an
//! update of the same bot (so its id, member and storage stay), and configured.

use std::collections::BTreeMap;
use std::path::Path;

use crossbeam_channel::{RecvTimeoutError, bounded};
use serde_json::{Value, json};
use zaun_community_engine::OperatorBotOp;
use zaun_community_protocol::command::bot::Configure;
use zaun_community_protocol::ids::BotId;

use super::package::{DevBot, dev_version};
use super::session::{Installed, Session, WAIT};
use crate::runtime::AdminJob;

fn failed(message: impl Into<String>) -> Value {
    json!({"code": "DEV", "message": message.into()})
}

impl Session<'_> {
    /// Runs an operator command on the community's bots, writing the members' events
    /// meanwhile; the answer or the error body.
    fn operator(&mut self, op: OperatorBotOp) -> Result<Value, Value> {
        let community = self.community.ok_or_else(|| failed("no community yet"))?;
        let (reply, answer) = bounded(1);
        let job = AdminJob::Operator {
            community,
            op: Box::new(op),
            reply,
        };
        self.admin
            .send(job)
            .map_err(|_| failed("the engine stopped"))?;
        let step = std::time::Duration::from_millis(50);
        let mut waited = std::time::Duration::ZERO;
        loop {
            match answer.recv_timeout(step) {
                Ok(r) => {
                    let r = r.map_err(|e| serde_json::to_value(e).unwrap_or_default());
                    self.drain();
                    return r;
                }
                Err(RecvTimeoutError::Disconnected) => return Err(failed("the engine stopped")),
                Err(RecvTimeoutError::Timeout) => {
                    self.drain();
                    waited += step;
                    if waited >= WAIT {
                        return Err(failed("the engine did not answer"));
                    }
                }
            }
        }
    }

    /// Writes every member event already sent.
    fn drain(&mut self) {
        while let Ok(o) = self.frames.try_recv() {
            self.port_out(o);
        }
    }

    /// Installs `bot`, granting what it asks for; its card.
    pub(super) fn install(&mut self, bot: DevBot) -> Result<Value, Value> {
        self.loads += 1;
        let version = dev_version(bot.version(), None, self.loads);
        let package = bot
            .package(&version, self.clock.now_ms())
            .map_err(|e| failed(e.to_string()))?;
        let card = self.operator(OperatorBotOp::Install {
            package,
            source: None,
            grants: None,
            role_position: None,
        })?;
        let bot_id = card["bot_id"].as_str().unwrap_or_default();
        let bot_id = BotId::from_b64(bot_id).map_err(|_| failed("the card has no bot id"))?;
        let member_id = card["member_id"].as_str().unwrap_or_default().to_owned();
        let name = card["name"].as_str().unwrap_or("bot").to_owned();
        self.names.insert(member_id, name);
        let before = self.registrations;
        self.load_mark = before;
        self.installed = Some(Installed {
            bot_id,
            bot,
            version,
        });
        let card = self.running(card)?;
        self.registered(before);
        Ok(card)
    }

    /// Waits a little for the bot's instance to register its commands (one that has none
    /// may never say so), so a reply means it is ready.
    fn registered(&mut self, before: u64) {
        let limit = std::time::Duration::from_secs(3);
        self.pump_until(|s| s.registrations > before, limit);
    }

    /// Swaps in the bot at `path` as an update of the installed one; its card.
    pub(super) fn reload(&mut self, path: &Path) -> Result<Value, Value> {
        let bot = DevBot::load(path).map_err(|e| failed(e.to_string()))?;
        let Some(installed) = &self.installed else {
            return self.install(bot);
        };
        if bot.app_id() != installed.bot.app_id() {
            return Err(failed(format!(
                "the app_id changed from {} to {}: restart dev to run the new bot",
                installed.bot.app_id(),
                bot.app_id()
            )));
        }
        let bot_id = installed.bot_id;
        self.loads += 1;
        let version = dev_version(bot.version(), Some(&installed.version), self.loads);
        let package = bot
            .package(&version, self.clock.now_ms())
            .map_err(|e| failed(e.to_string()))?;
        let before = self.registrations;
        self.load_mark = before;
        let card = self.operator(OperatorBotOp::Update {
            bot: bot_id,
            package,
            source: None,
        })?;
        if let Some(i) = &mut self.installed {
            i.bot = bot;
            i.version = version;
        }
        let card = self.running(card)?;
        self.registered(before);
        Ok(card)
    }

    /// Grants what a new version waits for, and starts a stopped or crashed bot again.
    fn running(&mut self, card: Value) -> Result<Value, Value> {
        let bot = self
            .installed
            .as_ref()
            .map(|i| i.bot_id)
            .ok_or_else(|| failed("no bot"))?;
        match card["state"].as_str() {
            Some("pending_approval") => {
                let grants = serde_json::from_value(card["requested"].clone())
                    .map_err(|e| failed(format!("the card's requested grants: {e}")))?;
                self.operator(OperatorBotOp::Grant { bot, grants })
            }
            Some("disabled" | "crashed") => self.operator(OperatorBotOp::Enable(bot)),
            _ => Ok(card),
        }
    }

    /// Sets the bot's settings; the values, secrets masked.
    pub(super) fn configure(&mut self, set: BTreeMap<String, String>) -> Result<Value, Value> {
        let bot_id = self
            .installed
            .as_ref()
            .map(|i| i.bot_id)
            .ok_or_else(|| failed("no bot"))?;
        self.operator(OperatorBotOp::Configure(Configure {
            bot_id,
            set,
            unset: Vec::new(),
        }))
    }
}
