//! Engine output for `bot:` connections: frames, bot loads and stops, file transfers.

use zaun_community_engine::bot_policy::{BotEffect, BotLoad};
use zaun_community_engine::transport::{Control, FileRef, Inbound, TransportRef};
use zaun_community_protocol::ids::BotId;

use super::super::conn::BotConn;
use super::super::link::Link;
use super::super::{convert, upload};
use super::Bridge;
use crate::runtime::LocalOutbound;

impl Bridge {
    pub(super) fn engine_output(&mut self, item: LocalOutbound) {
        match item {
            LocalOutbound::Text { to, text } => self.frame(&to, &text),
            LocalOutbound::Control(Control::Bot(BotEffect::Load(load))) => self.load(*load),
            LocalOutbound::Control(Control::Bot(BotEffect::Unload { bot_id })) => self.stop(bot_id),
            LocalOutbound::Control(Control::Close(to)) => {
                if let Some(bot) = self.bot_of(&to) {
                    self.stop(bot);
                }
            }
            LocalOutbound::Control(Control::ReceiveFile { from, offer, file }) => {
                self.receive_file(&from, &offer, file);
            }
            LocalOutbound::Control(other) => {
                self.log.debug(format_args!("bots: ignored {other:?}"));
            }
        }
    }

    fn bot_of(&self, tref: &TransportRef) -> Option<BotId> {
        self.conns.values().find(|c| c.tref == *tref).map(|c| c.bot)
    }

    fn frame(&mut self, to: &TransportRef, text: &str) {
        let Some(bot) = self.bot_of(to) else { return };
        let now = self.setup.clock.now_ms();
        let events = match self.conns.get_mut(&bot) {
            Some(conn) => conn.session.receive(text, now),
            None => return,
        };
        self.session_events(bot, events);
        self.transmit(bot);
    }

    /// Opens the bot's connection, greets the engine, then starts (or restarts) its
    /// component. Its first calls wait for the welcome.
    fn load(&mut self, load: BotLoad) {
        let bot = load.bot_id;
        let key = bot.to_b64();
        self.runtime.unload(&key);
        if !self.conns.contains_key(&bot) {
            let mut conn = BotConn::new(&load, &self.setup.host_key);
            let now = self.setup.clock.now_ms();
            if let Err(e) = conn.session.hello(now) {
                self.log.warn(format_args!("bot {key}: hello: {e}"));
                return;
            }
            let opened = Inbound::Opened(conn.tref.clone());
            if self.setup.link.inbound().send(opened).is_err() {
                return;
            }
            self.conns.insert(bot, conn);
            self.transmit(bot);
        } else if let Some(conn) = self.conns.get_mut(&bot) {
            conn.events.clone_from(&load.events);
        }
        let link = Box::new(Link {
            bot,
            tx: self.req_tx.clone(),
        });
        let loaded = self.runtime.load(
            &key,
            &load.component.0,
            convert::grants(&load),
            convert::limits(&load),
            link,
            Vec::new(),
        );
        match loaded {
            Ok(()) => self
                .log
                .info(format_args!("bot {} ({key}) loaded", load.app_id)),
            Err(e) => self.log.warn(format_args!("bot {key}: {e}")),
        }
    }

    pub(super) fn stop(&mut self, bot: BotId) {
        self.runtime.unload(&bot.to_b64());
        if let Some(mut conn) = self.conns.remove(&bot) {
            conn.fail_all("bot stopped");
            drop(self.setup.link.inbound().send(Inbound::Closed(conn.tref)));
        }
    }

    /// The engine accepted an upload's file: write it and report it received.
    fn receive_file(&mut self, from: &TransportRef, offer: &str, file: FileRef) {
        let Some(bot) = self.bot_of(from) else { return };
        let Some(pending) = self
            .conns
            .get_mut(&bot)
            .and_then(|c| c.uploads.remove(offer))
        else {
            return;
        };
        let path = self.setup.files.path(file);
        let input = match upload::store(&path, &pending.bytes) {
            Ok((size, sha3_256)) => Inbound::FileReceived {
                file,
                size,
                sha3_256,
            },
            Err(e) => {
                self.log.warn(format_args!("bot upload: {e}"));
                Inbound::FileFailed {
                    file,
                    reason: zaun_community_protocol::command::object::UploadFailure::Transfer,
                }
            }
        };
        drop(self.setup.link.inbound().send(input));
        let id = pending.attachment_id.unwrap_or_default();
        drop(
            pending
                .reply
                .send(Ok(serde_json::Value::String(id).to_string())),
        );
    }
}
