//! Joining a channel, and joining it again when the stay ends without anyone asking
//! (`recover.rs` decides when). A rejoin keeps the player, its queue and the bot's channel;
//! only the stay is replaced, so a transparent one tells the bot nothing but the members who
//! came or went meanwhile. The last failed attempt tells it `ended`, as a lost stay always did.

use std::sync::{Arc, PoisonError};
use std::time::Duration;

use zaun_bot_runtime::VoiceNotice;
use zaun_community_protocol::event::VoiceLeftReason;
use zaun_community_protocol::ids::{ChannelId, MemberId};
use zaun_voice::{JoinConfig, TrustHost, VoiceLink, VoiceOptions, VoiceSession};

use super::Worker;
use crate::bots::voice::recover;

/// How long every participant a bot's stay reached may be unreachable before the stay ends
/// and is joined again (a TURN server that restarted; see [`VoiceOptions::end_when_stranded`]).
const STRANDED: Duration = Duration::from_secs(20);

impl Worker {
    /// Joins `channel` as the bot and sends the player's audio there; returns once media
    /// can flow.
    pub(super) fn connect(&mut self, channel: ChannelId) -> Result<(), zaun_voice::Error> {
        let clock = Arc::clone(&self.setup.clock);
        let config = JoinConfig {
            member_key: self.setup.key.clone(),
            community: self.setup.community,
            channel,
            me: self.setup.me,
            // A music bot listens to nobody, and the host it runs in must hold no member's
            // media keys: members wrap it none, and it installs none (ADR-0020).
            options: VoiceOptions {
                self_deaf: true,
                never_listen: true,
                allow_direct: self.setup.direct,
                end_when_stranded: Some(STRANDED),
                // A peer's candidates must not make the host probe its own network.
                direct_peers: Some(zaun_bot_runtime::http::addr::is_public),
                ..VoiceOptions::default()
            },
            pins: Box::new(TrustHost::default()),
            wall: Box::new(move || clock.now_ms()),
        };
        let link: Arc<dyn VoiceLink> = Arc::clone(&self.link) as _;
        let session = VoiceSession::join(link, config)?;
        session.subscribe(&self.player);
        self.channel = Some(session.channel());
        self.participants = session.present_at_join().to_vec();
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(session);
        Ok(())
    }

    /// The stay ended (the host said why, or not): join again when nobody asked for the end,
    /// join `moved_to` when a moderator moved the bot, else stop and tell the bot.
    pub(super) fn stay_ended(
        &mut self,
        reason: Option<VoiceLeftReason>,
        moved_to: Option<ChannelId>,
    ) {
        if let (Some(VoiceLeftReason::Moved), Some(to)) = (reason, moved_to)
            && self.channel.is_some()
        {
            let members = self.drop_stay();
            self.channel = Some(to);
            self.recovery.moved(to, members, self.setup.clock.now_ms());
            return;
        }
        let Some(channel) = self.channel.filter(|_| recover::recoverable(reason)) else {
            return self.give_up(reason);
        };
        let members = self.drop_stay();
        let now = self.setup.clock.now_ms();
        if !self.recovery.ended(channel, reason, members, now) {
            self.give_up(reason);
        }
    }

    /// Makes the rejoin attempt that is due, if one is.
    pub(super) fn rejoin_due(&mut self) {
        let Some(channel) = self.recovery.due(self.setup.clock.now_ms()) else {
            return;
        };
        let joined = self.connect(channel);
        let now = self.setup.clock.now_ms();
        match joined {
            Ok(()) => {
                let before = self.recovery.rejoined(now);
                let after = self.members();
                let (came, went) = recover::changes(&before, &after);
                for m in went {
                    self.notify(VoiceNotice::MemberLeft(m.to_b64()));
                }
                for m in came {
                    self.notify(VoiceNotice::MemberJoined(m.to_b64()));
                }
            }
            Err(e) => {
                if let Err(reason) = self.recovery.failed(now, recover::transient(&e)) {
                    self.give_up(reason);
                }
            }
        }
    }

    /// Ends the stay for good and tells the bot why.
    fn give_up(&mut self, reason: Option<VoiceLeftReason>) {
        let why = reason.map(|r| format!("{r:?}").to_lowercase());
        self.end_stay();
        self.notify(VoiceNotice::Ended(why));
    }

    /// Leaves the stay alone, keeping the player, the queue and the channel; the members it
    /// knew of.
    fn drop_stay(&mut self) -> Vec<MemberId> {
        self.participants.clear();
        let session = self
            .slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        session.map_or_else(Vec::new, |s| {
            let members = s.members();
            s.unsubscribe(&self.player);
            s.leave();
            members
        })
    }

    fn members(&self) -> Vec<MemberId> {
        let slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        slot.as_ref().map_or_else(Vec::new, VoiceSession::members)
    }
}
