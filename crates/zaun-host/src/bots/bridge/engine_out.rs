//! Engine output for `bot:` connections: frames and file transfers (bot loads and stops:
//! `load.rs`).

use zaun_community_engine::bot_policy::BotEffect;
use zaun_community_engine::transport::{Control, FileRef, Inbound, TransportRef};
use zaun_community_protocol::ids::BotId;

use super::Bridge;
use crate::bots::{download, upload};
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
            LocalOutbound::Control(Control::Bot(BotEffect::Review {
                bot_id,
                review_id,
                item,
            })) => self.review(bot_id, review_id, &item),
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
            LocalOutbound::Control(Control::SendFile {
                to, file, relay, ..
            }) => self.send_file(to, file, relay.is_some()),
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

    /// The engine sends a file to a bot that asked for it (`attachment.download`): its
    /// download gets the range it asked for, from the host's copy. A relay-only file has none
    /// here. The transfer slot is freed either way.
    fn send_file(&mut self, to: TransportRef, file: FileRef, relay: bool) {
        let pending = self
            .bot_of(&to)
            .and_then(|bot| self.conns.get_mut(&bot))
            .and_then(|c| c.downloads.remove(&file.attachment.to_b64()));
        if let Some(p) = pending {
            let answer = if relay {
                Err(download::relay_only())
            } else {
                download::read_range(&self.setup.files.path(file), p.offset, p.max).map_err(|e| {
                    self.log.warn(format_args!("bot download: {e}"));
                    super::requests::refuse("NOT_FOUND", "file")
                })
            };
            drop(p.reply.send(answer));
        }
        drop(
            self.setup
                .link
                .inbound()
                .send(Inbound::FileSent { to, file }),
        );
    }
}
