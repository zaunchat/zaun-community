//! Engine output for `bot:` connections: frames, bot loads and stops, file transfers.

use std::sync::Arc;

use zaun_bot_runtime::BotInput;
use zaun_community_engine::bot_policy::{BotEffect, BotLoad};
use zaun_community_engine::transport::{Control, FileRef, Inbound, TransportRef};
use zaun_community_protocol::ids::BotId;

use super::super::conn::BotConn;
use super::super::link::Link;
use super::super::voice::{BotVoice, VoiceSetup};
use super::super::{convert, upload};
use super::Bridge;
use crate::runtime::LocalOutbound;

impl Bridge {
    pub(super) fn engine_output(&mut self, item: LocalOutbound) {
        match item {
            LocalOutbound::Text { to, text } => self.frame(&to, &text),
            LocalOutbound::Control(Control::Bot(BotEffect::Load(load))) => self.load(*load),
            LocalOutbound::Control(Control::Bot(BotEffect::Unload { bot_id })) => self.stop(bot_id),
            LocalOutbound::Control(Control::Bot(BotEffect::DeleteData { bot_id })) => {
                self.stop(bot_id);
                let key = bot_id.to_b64();
                if let Err(e) = self.runtime.delete_data(&key) {
                    self.log
                        .warn(format_args!("bot {key}: storage not deleted: {e}"));
                }
            }
            LocalOutbound::Control(Control::Bot(BotEffect::Config { bot_id, config })) => {
                let key = bot_id.to_b64();
                if let Err(e) = self.runtime.configure(&key, config.0) {
                    self.log
                        .warn(format_args!("bot {key}: new configuration: {e}"));
                }
            }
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
        let now = self.setup.clock.now_ms();
        let Some(bot) = self.bot_of(to) else {
            // The engine believes in a bot connection the bridge does not have: whatever it
            // sends there (interactions included) is lost.
            if self
                .unknown_warned_ms
                .is_none_or(|t| now.saturating_sub(t) >= 60_000)
            {
                self.unknown_warned_ms = Some(now);
                self.log.warn(format_args!(
                    "bots: engine output for {}, which no loaded bot has; dropped",
                    to.0
                ));
            }
            return;
        };
        let events = match self.conns.get_mut(&bot) {
            Some(conn) => conn.session.receive(text, now),
            None => return,
        };
        self.session_events(bot, events);
        self.transmit(bot);
    }

    /// Opens the bot's connection, greets the engine, then starts (or restarts) its
    /// component. Its first calls wait for the welcome. Neither stopping the old instance
    /// nor compiling the new one blocks this thread (the runtime does both on the bot's own
    /// thread), so one bot's update never stalls the others.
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
            conn.caps.clone_from(&load.grants.capabilities);
        }
        let voice = self.voice_for(&load);
        let link = Box::new(Link {
            bot,
            tx: self.req_tx.clone(),
            voice,
        });
        let loaded = self.runtime.load(
            &key,
            &load.component.0,
            convert::grants(&load),
            convert::limits(&load),
            link,
            load.config.0.clone(),
        );
        match loaded {
            Ok(()) => self
                .log
                .info(format_args!("bot {} ({key}) loaded", load.app_id)),
            Err(e) => {
                self.log.warn(format_args!("bot {key}: {e}"));
                return;
            }
        }
        // A reload (an update, new grants) keeps the welcomed connection, so
        // no welcome will deliver `ready`: the new instance gets it here, first.
        if let Some(conn) = self.conns.get(&bot).filter(|c| c.ready) {
            let ready = BotInput::Event(convert::ready(bot, conn));
            if let Err(e) = self.runtime.deliver(&key, ready) {
                self.log
                    .debug(format_args!("bot {key}: ready not delivered: {e}"));
            }
        }
    }

    /// The bot's voice thread when it may join voice (ADR-0020): kept across reloads, dropped
    /// (leaving the channel) when the grant goes.
    fn voice_for(&mut self, load: &BotLoad) -> Option<Arc<BotVoice>> {
        let conn = self.conns.get_mut(&load.bot_id)?;
        let Some(key) = &load.voice_key else {
            conn.voice = None;
            if convert::grants(load).capabilities.voice {
                self.log.warn(format_args!(
                    "bot {}: granted voice but the host kept no member key for it (lost by an \
                     update on zaun-host 0.3.0); reinstall the bot to join voice",
                    load.app_id
                ));
            }
            return None;
        };
        if conn.voice.is_none() {
            let setup = VoiceSetup {
                bot: load.bot_id,
                community: load.community,
                me: load.member_id,
                key: (*key.0).clone(),
                http: Arc::new(self.setup.runtime.http.clone()),
                caps: convert::grants(load).capabilities,
                clock: Arc::clone(&self.setup.clock),
                direct: self.setup.voice_direct,
                notices: self.notices.0.clone(),
                ogg_budget: convert::limits(load)
                    .memory_bytes
                    .min(crate::bots::voice::OGG_BUDGET_MAX),
            };
            match BotVoice::start(setup, self.req_tx.clone()) {
                Ok(v) => conn.voice = Some(v),
                Err(e) => self.log.warn(format_args!("bot voice: {e}")),
            }
        }
        conn.voice.clone()
    }

    pub(super) fn stop(&mut self, bot: BotId) {
        self.runtime.unload(&bot.to_b64());
        self.watch.forget_bot(bot);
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
        // The plain id, as `HostLink::upload` promises (not a JSON string).
        let id = pending.attachment_id.unwrap_or_default();
        drop(pending.reply.send(Ok(id)));
    }
}
