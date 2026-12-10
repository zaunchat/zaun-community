//! Bots' calls into sessions (session events back to bots: `events.rs`).

use zaun_community_protocol::command::Command;
use zaun_community_protocol::ids::{BotId, ChannelId};

use super::Bridge;
use crate::bots::conn::Waiter;
use crate::bots::download::PendingDownload;
use crate::bots::link::Request;
use crate::bots::upload::{self, PendingUpload};

pub(super) fn refuse(code: &str, message: impl std::fmt::Display) -> String {
    serde_json::json!({ "code": code, "message": message.to_string() }).to_string()
}

impl Bridge {
    pub(super) fn request(&mut self, req: Request) {
        let bot = req.bot();
        if let Request::Command { kind, body, .. } = &req
            && let Some(id) = super::watch::interaction_of(kind, body)
        {
            self.watch.answered(&id);
        }
        let Some(conn) = self.conns.get_mut(&bot) else {
            req.fail(refuse("NOT_FOUND", "bot not connected"));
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
            Request::Download {
                channel,
                attachment,
                offset,
                max,
                reply,
                ..
            } => {
                self.download(
                    bot,
                    &channel,
                    &attachment,
                    PendingDownload { reply, offset, max },
                );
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
            Request::Download { .. } => return,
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

    /// Sends `attachment.download`; its answer, then the engine's `SendFile`, finish it.
    fn download(&mut self, bot: BotId, channel: &str, attachment: &str, pending: PendingDownload) {
        let body = serde_json::json!({ "attachment_id": attachment }).to_string();
        match self.send(bot, "attachment.download", Some(channel), &body) {
            Ok(Some(id)) => {
                self.waiting(bot)
                    .map(|w| w.insert(id, Waiter::Download(pending)));
            }
            Ok(None) => drop(pending.reply.send(Err(refuse("INTERNAL", "download")))),
            Err(e) => drop(pending.reply.send(Err(e))),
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
}
