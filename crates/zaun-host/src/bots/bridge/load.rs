//! Bots loaded and stopped as the engine says, each with its voice when granted.

use std::sync::Arc;

use zaun_bot_runtime::BotInput;
use zaun_community_engine::bot_policy::BotLoad;
use zaun_community_engine::transport::Inbound;
use zaun_community_protocol::ids::BotId;

use super::Bridge;
use crate::bots::conn::BotConn;
use crate::bots::convert;
use crate::bots::cursors::Saved;
use crate::bots::link::Link;
use crate::bots::voice::{BotVoice, VoiceSetup};

impl Bridge {
    /// Opens the bot's connection, greets the engine, then starts (or restarts) its
    /// component. Its first calls wait for the welcome. Neither stopping the old instance
    /// nor compiling the new one blocks this thread (the runtime does both on the bot's own
    /// thread), so one bot's update never stalls the others.
    pub(super) fn load(&mut self, load: BotLoad) {
        let bot = load.bot_id;
        let key = bot.to_b64();
        self.runtime.unload(&key);
        if !self.conns.contains_key(&bot) {
            let now = self.setup.clock.now_ms();
            let saved = crate::bots::cursors::load(&self.setup.runtime.storage_dir, bot);
            let mut conn = BotConn::new(&load, &self.setup.host_key, saved, now);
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
            convert::limits(&load, self.setup.runtime.http.timeout, self.setup.budgets),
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
                ogg_budget: convert::limits(
                    load,
                    self.setup.runtime.http.timeout,
                    self.setup.budgets,
                )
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
        self.save_cursors(bot, true);
        self.runtime.unload(&bot.to_b64());
        self.watch.forget_bot(bot);
        self.reviews_of_stopped(bot);
        if let Some(mut conn) = self.conns.remove(&bot) {
            conn.fail_all("bot stopped");
            drop(self.setup.link.inbound().send(Inbound::Closed(conn.tref)));
        }
    }
}

impl Bridge {
    /// Writes the bot's cursors when they moved (`cursors.rs`), or always with `touch` (a
    /// stop: the time says how long it was away).
    pub(super) fn save_cursors(&mut self, bot: BotId, touch: bool) {
        let now = self.setup.clock.now_ms();
        let Some(conn) = self.conns.get_mut(&bot) else {
            return;
        };
        if !conn.ready {
            return;
        }
        let saved = Saved::of(&conn.session, now);
        if !touch && conn.saved.as_ref().is_some_and(|s| s.same(&saved)) {
            return;
        }
        match crate::bots::cursors::save(&self.setup.runtime.storage_dir, bot, &saved) {
            Ok(()) => conn.saved = Some(saved),
            Err(e) => self
                .log
                .warn(format_args!("bot {}: cursors not saved: {e}", bot.to_b64())),
        }
    }
}
