//! Bots' calls into sessions, and session events back to bots.

use zaun_bot_runtime::BotInput;
use zaun_community_engine::transport::Inbound;
use zaun_community_protocol::client::ClientEvent;
use zaun_community_protocol::command::Command;
use zaun_community_protocol::ids::{BotId, ChannelId};

use super::super::conn::Waiter;
use super::super::convert;
use super::super::link::{Answer, Request};
use super::super::upload::{self, PendingUpload};
use super::Bridge;

fn refuse(code: &str, message: impl std::fmt::Display) -> String {
    serde_json::json!({ "code": code, "message": message.to_string() }).to_string()
}

impl Bridge {
    pub(super) fn request(&mut self, req: Request) {
        let bot = match &req {
            Request::Command { bot, .. } | Request::Upload { bot, .. } => *bot,
        };
        if let Request::Command { kind, body, .. } = &req
            && let Some(id) = super::watch::interaction_of(kind, body)
        {
            self.watch.answered(&id);
        }
        let Some(conn) = self.conns.get_mut(&bot) else {
            let reply = match req {
                Request::Command { reply, .. } | Request::Upload { reply, .. } => reply,
            };
            drop(reply.send(Err(refuse("NOT_FOUND", "bot not connected"))));
            return;
        };
        if !conn.ready {
            conn.queued.push(req);
            return;
        }
        // Presence goes out at most every 3 s, the latest winning (bridge/presence.rs).
        let req = match req {
            Request::Command {
                kind, body, reply, ..
            } if kind == "signal.presence" => {
                drop(reply.send(Ok("{}".to_owned())));
                self.presence(bot, body);
                return;
            }
            other => other,
        };
        let (kind, channel, body, waiter, reply) = match req {
            Request::Command {
                kind,
                channel,
                body,
                reply,
                ..
            } => (kind, channel, body, None, reply),
            Request::Upload {
                channel,
                name,
                mime,
                bytes,
                reply,
                ..
            } => {
                let body = upload::declare(&name, &mime, &bytes);
                let pending = PendingUpload {
                    bytes,
                    reply: reply.clone(),
                    attachment_id: None,
                };
                (
                    "attachment.upload".to_owned(),
                    Some(channel),
                    body,
                    Some(pending),
                    reply,
                )
            }
        };
        let sent = self.send(bot, &kind, channel.as_deref(), &body);
        match (sent, waiter) {
            (Ok(Some(id)), Some(pending)) => {
                self.waiting(bot)
                    .map(|w| w.insert(id, Waiter::Upload(pending)));
            }
            (Ok(Some(id)), None) => {
                self.waiting(bot)
                    .map(|w| w.insert(id, Waiter::Command(reply)));
            }
            (Ok(None), _) => drop(reply.send(Ok("{}".to_owned()))),
            (Err(e), _) => drop(reply.send(Err(e))),
        }
        self.transmit(bot);
    }

    fn waiting(
        &mut self,
        bot: BotId,
    ) -> Option<&mut std::collections::HashMap<zaun_community_protocol::ids::RequestId, Waiter>>
    {
        self.conns.get_mut(&bot).map(|c| &mut c.waiting)
    }

    pub(super) fn send(
        &mut self,
        bot: BotId,
        kind: &str,
        channel: Option<&str>,
        body: &str,
    ) -> Result<Option<zaun_community_protocol::ids::RequestId>, String> {
        // Refused as the engine refuses a member's malformed command: with the field (or
        // feature) at fault, which the bot reads as the error's detail.
        let command = Command::parse(kind, body).map_err(|e| {
            let mut error = zaun_community_engine::service::body_error(&e);
            error.message = e.to_string();
            serde_json::to_string(&error).unwrap_or_else(|_| refuse("BAD_REQUEST", &e))
        })?;
        let channel = match channel {
            Some(c) => {
                Some(ChannelId::from_b64(c).map_err(|_| refuse("BAD_REQUEST", "channel_id"))?)
            }
            None => None,
        };
        let now = self.setup.clock.now_ms();
        let conn = self
            .conns
            .get_mut(&bot)
            .ok_or_else(|| refuse("NOT_FOUND", "bot"))?;
        let community = Some(conn.community);
        conn.session
            .send_command(&command, community, channel, now)
            .map_err(|e| refuse("BAD_REQUEST", e))
    }

    pub(super) fn session_event(&mut self, bot: BotId, event: ClientEvent) {
        match event {
            ClientEvent::Welcome(_) => {
                let queued = match self.conns.get_mut(&bot) {
                    Some(c) => {
                        c.ready = true;
                        std::mem::take(&mut c.queued)
                    }
                    None => return,
                };
                for req in queued {
                    self.request(req);
                }
                if let Some(conn) = self.conns.get(&bot) {
                    let ready = BotInput::Event(convert::ready(bot, conn));
                    if let Err(e) = self.runtime.deliver(&bot.to_b64(), ready) {
                        self.log.debug(format_args!(
                            "bot {}: ready not delivered: {e}",
                            bot.to_b64()
                        ));
                    }
                }
            }
            ClientEvent::WelcomeRejected(e) => {
                self.log.warn(format_args!(
                    "bot {}: welcome rejected: {e:?}",
                    bot.to_b64()
                ));
                self.stop(bot);
            }
            ClientEvent::Response(r) => self.response(
                bot,
                r.request_id,
                r.result
                    .map(|raw| raw.get().to_owned())
                    .map_err(|e| serde_json::to_string(&e).unwrap_or_default()),
            ),
            ClientEvent::GaveUp { request_id, .. } => {
                self.response(bot, request_id, Err(refuse("INTERNAL", "no answer")));
            }
            ClientEvent::Event(ev) => {
                let Some(conn) = self.conns.get(&bot) else {
                    return;
                };
                // The bot's voice stay takes the voice events; signals and keys are its alone.
                if conn.voice.as_ref().is_some_and(|v| v.host_event(&ev.event)) {
                    return;
                }
                let kind = ev.envelope.kind.as_str();
                let interaction = (kind == "interaction.created")
                    .then(|| super::watch::interaction_of("interaction.", ev.envelope.body.get()))
                    .flatten();
                let input = if kind == "interaction.created" {
                    BotInput::Interaction(ev.envelope.body.get().to_owned())
                } else {
                    let wanted = convert::wants(&conn.events, &conn.caps, kind);
                    // The runtime learns of every new DM, subscribed or not, so a message in
                    // it says `is-dm`.
                    if !wanted && kind != "dm.created" {
                        return;
                    }
                    let Ok(json) = serde_json::to_string(&ev.envelope) else {
                        return;
                    };
                    if wanted {
                        BotInput::Event(json)
                    } else {
                        BotInput::Track(json)
                    }
                };
                let kind = kind.to_owned();
                match self.runtime.deliver(&bot.to_b64(), input) {
                    Ok(()) => {
                        if let Some(id) = interaction {
                            let now = self.setup.clock.now_ms();
                            self.watch.delivered(bot, id, now);
                        }
                    }
                    // A member waits on an interaction: its loss is not routine.
                    Err(e) if kind == "interaction.created" => self.log.warn(format_args!(
                        "bot {}: an interaction was not delivered: {e}",
                        bot.to_b64()
                    )),
                    Err(e) => self.log.debug(format_args!(
                        "bot {}: {kind} not delivered: {e}",
                        bot.to_b64()
                    )),
                }
            }
            // A sequenced stream skipped: what follows on it is held until `sync.resume` fills
            // the hole. (Interactions are live, never held.) Once a minute per bot.
            ClientEvent::Gap(g) if self.gap_warned.due(bot, self.setup.clock.now_ms()) => {
                self.log.warn(format_args!(
                    "bot {}: event stream gap ({:?} {:?}: expected {}, got {}); later events wait \
                 for the resume",
                    bot.to_b64(),
                    g.stream,
                    g.channel_id.map(|c| c.to_b64()),
                    g.expected,
                    g.received
                ))
            }
            ClientEvent::Gap(_) => {}
            other => self
                .log
                .debug(format_args!("bot {}: {other:?}", bot.to_b64())),
        }
    }

    fn response(
        &mut self,
        bot: BotId,
        id: zaun_community_protocol::ids::RequestId,
        result: Answer,
    ) {
        let Some(conn) = self.conns.get_mut(&bot) else {
            return;
        };
        match conn.waiting.remove(&id) {
            Some(Waiter::Command(reply)) => drop(reply.send(result)),
            Some(Waiter::Upload(mut pending)) => {
                let attachment = result.as_ref().ok().and_then(|body| {
                    serde_json::from_str::<serde_json::Value>(body)
                        .ok()?
                        .get("attachment_id")?
                        .as_str()
                        .map(str::to_owned)
                });
                let Some(id) = attachment else {
                    drop(
                        pending
                            .reply
                            .send(result.and(Err(refuse("INTERNAL", "upload")))),
                    );
                    return;
                };
                let size = u64::try_from(pending.bytes.len()).unwrap_or(u64::MAX);
                pending.attachment_id = Some(id.clone());
                let offer = Inbound::FileOffered {
                    from: conn.tref.clone(),
                    offer: id.clone(),
                    caption: upload::caption(&id),
                    size,
                };
                conn.uploads.insert(id, pending);
                drop(self.setup.link.inbound().send(offer));
            }
            None => {}
        }
    }
}
