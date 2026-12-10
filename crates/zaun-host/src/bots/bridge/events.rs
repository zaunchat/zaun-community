//! Session events back to bots, and the answers to their waiting calls.

use zaun_bot_runtime::BotInput;
use zaun_community_engine::transport::Inbound;
use zaun_community_protocol::client::ClientEvent;
use zaun_community_protocol::ids::BotId;

use super::Bridge;
use super::requests::refuse;
use crate::bots::conn::Waiter;
use crate::bots::convert;
use crate::bots::link::Answer;
use crate::bots::upload;

impl Bridge {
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
            Some(Waiter::Download(pending)) => {
                let attachment = result.as_ref().ok().and_then(|body| {
                    serde_json::from_str::<serde_json::Value>(body)
                        .ok()?
                        .get("attachment_id")?
                        .as_str()
                        .map(str::to_owned)
                });
                match (result, attachment) {
                    (Err(e), _) => drop(pending.reply.send(Err(e))),
                    (Ok(_), None) => drop(pending.reply.send(Err(refuse("INTERNAL", "download")))),
                    // The engine's `SendFile` follows its answer (texts go before controls).
                    (Ok(_), Some(id)) => drop(conn.downloads.insert(id, pending)),
                }
            }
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
