//! A bot's presence (§10.5): the engine takes one `signal.presence` per member per 3 s and
//! drops the rest, so the bridge keeps the bot's latest and sends it when the window allows.

use zaun_community_protocol::ids::BotId;

use super::Bridge;

/// The engine's presence window (`sig_state::SIGNAL_MS`).
const WINDOW_MS: u64 = 3_000;

impl Bridge {
    /// Keeps `body` as the bot's next presence and sends it if the window allows.
    pub(super) fn presence(&mut self, bot: BotId, body: String) {
        if let Some(conn) = self.conns.get_mut(&bot) {
            conn.presence_pending = Some(body);
        }
        self.flush_presence(bot);
    }

    /// Sends the bot's pending presence when its window is open.
    pub(super) fn flush_presence(&mut self, bot: BotId) {
        let now = self.setup.clock.now_ms();
        let Some(conn) = self.conns.get_mut(&bot) else {
            return;
        };
        let open = conn
            .presence_sent_ms
            .is_none_or(|t| now >= t.saturating_add(WINDOW_MS));
        if !conn.ready || !open {
            return;
        }
        let Some(body) = conn.presence_pending.take() else {
            return;
        };
        conn.presence_sent_ms = Some(now);
        if let Err(e) = self.send(bot, "signal.presence", None, &body) {
            self.log
                .debug(format_args!("bot {}: presence: {e}", bot.to_b64()));
        }
        self.transmit(bot);
    }
}
