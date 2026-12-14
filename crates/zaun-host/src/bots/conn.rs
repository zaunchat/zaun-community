//! One hosted bot's protocol session over the local link.

use std::collections::HashMap;

use crossbeam_channel::Sender;
use zaun_community_engine::bot_policy::{BotLoad, bot_ref};
use zaun_community_engine::transport::TransportRef;
use zaun_community_protocol::client::{Dialled, ExpectedHost, Session, SessionConfig};
use zaun_community_protocol::command::object::Binding;
use zaun_community_protocol::command::object::Capabilities;
use zaun_community_protocol::ids::{BotId, CommunityId, MemberId, RequestId};
use zaun_community_protocol::keys::PublicKey;

use super::cursors::Saved;
use super::download::PendingDownload;
use super::link::{Answer, Request};
use super::upload::PendingUpload;

/// A bot's connection: its session, the calls waiting for answers, and the calls that wait
/// for the welcome.
pub(super) struct BotConn {
    pub(super) bot: BotId,
    pub(super) tref: TransportRef,
    pub(super) community: CommunityId,
    pub(super) member: MemberId,
    pub(super) events: Vec<String>,
    pub(super) caps: Capabilities,
    pub(super) session: Session,
    pub(super) ready: bool,
    pub(super) waiting: HashMap<RequestId, Waiter>,
    pub(super) queued: Vec<Request>,
    pub(super) uploads: HashMap<String, PendingUpload>,
    /// Downloads whose `attachment.download` was answered, by attachment id, waiting for the
    /// engine's `SendFile`.
    pub(super) downloads: HashMap<String, PendingDownload>,
    /// The bot's voice thread, when it may join voice (ADR-0020).
    pub(super) voice: Option<std::sync::Arc<super::voice::BotVoice>>,
    /// The bot's latest `signal.presence` body not sent yet (§10.5 window).
    pub(super) presence_pending: Option<String>,
    /// When the last one went out, ms.
    pub(super) presence_sent_ms: Option<u64>,
    /// The cursors last written (`cursors.rs`).
    pub(super) saved: Option<Saved>,
}

/// Who waits for a response.
pub(super) enum Waiter {
    /// A bot's command.
    Command(Sender<Answer>),
    /// The `attachment.upload` of an upload, whose bytes go next.
    Upload(PendingUpload),
    /// The `attachment.download` of a download, whose file comes next.
    Download(PendingDownload),
}

impl BotConn {
    /// A session for `load`, bound to its member, not yet greeted. It resumes from `saved`
    /// (the cursors written before a restart) when they are fresh, and otherwise starts at
    /// the heads: a bot is never handed as new what it already had, or what happened before
    /// it was there (`cursors.rs`).
    pub(super) fn new(
        load: &BotLoad,
        host_key: &PublicKey,
        saved: Option<Saved>,
        now_ms: u64,
    ) -> Self {
        let mut config =
            SessionConfig::new(ExpectedHost::Key(host_key.clone()), Some(load.community));
        config.binding = Some(Binding {
            community_id: load.community,
            member_id: load.member_id,
        });
        // The local link reaches this host itself: there is no address to check (§4.2).
        config.dialled = Dialled::Local;
        // Nothing is relayed: large frames are fine, and acks can wait for 32 frames.
        config.ack_every_frames = 8;
        // A local link never goes away unnoticed: no prompt acks for the host to watch.
        // Nor does holding its pushes save a relayed message.
        config.capabilities.retain(|c| {
            c != zaun_community_protocol::client::ACK_PROMPT
                && c != zaun_community_protocol::client::PUSH_HOLD
        });
        // A bot reacts to events: history read back is never news to it.
        config.live_only = true;
        let mut session = Session::new(config);
        let saved = saved.filter(|s| s.fresh(now_ms));
        match &saved {
            Some(s) => {
                session.set_incarnation(s.incarnation);
                session.cursors_mut().seed(&s.cursors);
            }
            // Channels start at their heads as the first resume lists them (`live_only`).
            None => session.cursors_mut().set_member(load.member_head),
        }
        Self {
            bot: load.bot_id,
            tref: TransportRef(bot_ref(load.bot_id)),
            community: load.community,
            member: load.member_id,
            events: load.events.clone(),
            caps: load.grants.capabilities.clone(),
            session,
            ready: false,
            waiting: HashMap::new(),
            queued: Vec::new(),
            uploads: HashMap::new(),
            downloads: HashMap::new(),
            voice: None,
            presence_pending: None,
            presence_sent_ms: None,
            saved,
        }
    }

    /// Fails every waiting call (the bot is stopping).
    pub(super) fn fail_all(&mut self, why: &str) {
        let err = serde_json::json!({ "code": "INTERNAL", "message": why }).to_string();
        for (_, w) in self.waiting.drain() {
            match w {
                Waiter::Command(reply) => drop(reply.send(Err(err.clone()))),
                Waiter::Upload(up) => drop(up.reply.send(Err(err.clone()))),
                Waiter::Download(down) => drop(down.reply.send(Err(err.clone()))),
            }
        }
        for up in self.uploads.drain().map(|(_, u)| u) {
            drop(up.reply.send(Err(err.clone())));
        }
        for down in self.downloads.drain().map(|(_, d)| d) {
            drop(down.reply.send(Err(err.clone())));
        }
        for req in self.queued.drain(..) {
            req.fail(err.clone());
        }
    }
}
