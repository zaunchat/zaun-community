//! What the bridge passes on: sessions' texts to the engine, runtime reports to the logs.

use zaun_bot_runtime::RuntimeReport;
use zaun_community_engine::transport::Inbound;
use zaun_community_protocol::client::ClientEvent;
use zaun_community_protocol::ids::BotId;

use super::Bridge;

impl Bridge {
    /// Drains the session's outbound texts into the engine.
    pub(super) fn transmit(&mut self, bot: BotId) {
        let Some(conn) = self.conns.get_mut(&bot) else {
            return;
        };
        let texts = conn.session.drain_transmit();
        for text in texts {
            let input = Inbound::Text(conn.tref.clone(), text);
            if self.setup.link.inbound().send(input).is_err() {
                return;
            }
        }
    }

    pub(super) fn report(&mut self, report: RuntimeReport) {
        let now = self.setup.clock.now_ms();
        match &report {
            RuntimeReport::Log {
                bot_id,
                level,
                line,
            } => {
                let level = format!("{level:?}").to_lowercase();
                self.logs.push(bot_id, format!("{now} {level} {line}"));
            }
            RuntimeReport::Trapped { bot_id, error } => {
                self.logs.push(bot_id, format!("{now} trap {error}"));
            }
            RuntimeReport::Disabled { bot_id, reason } => {
                self.logs.push(bot_id, format!("{now} disabled {reason}"));
            }
            _ => {}
        }
        match report {
            RuntimeReport::Verdict {
                bot_id,
                review_id,
                verdict,
            } => self.reviewed(&bot_id, review_id, verdict),
            RuntimeReport::Disabled { bot_id, .. } => {
                self.log.warn(format_args!(
                    "bot {bot_id}: disabled after repeated crashes"
                ));
                if let Ok(bot) = BotId::from_b64(&bot_id) {
                    (self.setup.crashed)(bot);
                }
            }
            RuntimeReport::Trapped { bot_id, error } => {
                self.log.warn(format_args!("bot {bot_id}: {error}"));
            }
            other => self.log.debug(format_args!("bots: {other:?}")),
        }
    }

    pub(super) fn session_events(&mut self, bot: BotId, events: Vec<ClientEvent>) {
        for event in events {
            self.session_event(bot, event);
        }
    }
}
