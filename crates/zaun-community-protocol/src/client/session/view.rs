//! Tiered push (§10.5): telling the host which channel is viewed, `channel.activity`
//! digests, and fetching a viewed channel's events the host did not push.

use super::Session;
use crate::client::ClientError;
use crate::client::cursors::Viewing;
use crate::command::object::Stream;
use crate::command::signal::Presence;
use crate::command::sync;
use crate::event::{ChannelActivity, Event};
use crate::ids::ChannelId;
use crate::json::Patch;
use crate::limits::PAGE_LARGE;

impl Session {
    /// Tells the host the channel this client views (`None`: none) with
    /// `signal.presence { viewing }`, and fetches that channel with `sync.events` when the
    /// host reported events above its cursor (§10.5). The host forgets what a connection
    /// views at every `session.hello`, so call it again after each welcome, also with
    /// `None`: a connection that never said gets every channel's events in full.
    ///
    /// # Errors
    /// As [`Session::send_signal`]; a framing or RNG error from the fetch.
    pub fn set_viewing(
        &mut self,
        channel: Option<ChannelId>,
        now_ms: u64,
    ) -> Result<(), ClientError> {
        let body = Presence {
            viewing: channel.map_or(Patch::Clear, Patch::Set),
            ..Presence::default()
        };
        // The fetch goes first: the host answers it before it learns of the view, so the
        // page arrives before the digest the view may trigger (which then shows nothing
        // new) and before any event it then pushes in full.
        if let Some(id) = channel.filter(|id| self.cursors.behind(id)) {
            self.fetch_now(id, now_ms)?;
        }
        self.send_signal(&body, self.community_id(), None)?;
        self.sent_ms = Some(now_ms);
        self.cursors.set_viewing(Viewing::of(channel));
        Ok(())
    }

    /// `channel.activity`: records each channel's head (unread state) and, from a host that
    /// counts (`activity.counts`), its unread posts and mentions; fetches the
    /// viewed channel if it is ahead of the cursor (the digest may have been made before
    /// the host learnt of the view).
    pub(super) fn on_activity(&mut self, activity: &ChannelActivity) {
        for entry in &activity.channels {
            let applied = self.cursors.channel(&entry.channel_id).unwrap_or(0);
            if let Some(posts) = entry.messages
                && entry.head_seq > applied
            {
                let mentions = entry.mentions.unwrap_or(0);
                self.cursors.note_counts(entry.channel_id, posts, mentions);
            }
            self.cursors.note_head(entry.channel_id, entry.head_seq);
        }
        if let Viewing::Channel(id) = self.cursors.viewing()
            && self.cursors.behind(&id)
            && activity.channels.iter().any(|e| e.channel_id == id)
        {
            self.follow_ups
                .push(fetch_body(id, self.cursors.channel(&id)));
        }
    }

    /// Whether a channel event at `seq` skips ahead in a channel the client does not view:
    /// the host sends those only when they mention the member, so it is no gap to repair now
    /// (§10.5). Then its head is recorded, and the caller reports the event at once without
    /// moving the cursor; it comes again, in order, when the channel is viewed and fetched
    /// (events are idempotent upserts, §9.4).
    pub(super) fn ahead_in_background(&mut self, channel: ChannelId, seq: u64) -> bool {
        let applied = self.cursors.channel(&channel).unwrap_or(0);
        let ahead = self.cursors.in_background(channel) && seq > applied.saturating_add(1);
        if ahead {
            self.cursors.note_head(channel, seq);
        }
        ahead
    }

    /// Sends `sync.events` for `id` from its cursor now, tracked like a resume page: its
    /// `has_more` continues the stream, and a push that lands meanwhile waits for it.
    fn fetch_now(&mut self, id: ChannelId, now_ms: u64) -> Result<(), ClientError> {
        let body = fetch_body(id, self.cursors.channel(&id));
        self.submit_resume(&body, now_ms)?;
        self.resumes_in_flight += 1;
        Ok(())
    }
}

/// `sync.events` for channel `id` from `after`.
fn fetch_body(id: ChannelId, after: Option<u64>) -> sync::Events {
    sync::Events {
        stream: Stream::Channel,
        channel_id: Some(id),
        after: after.unwrap_or(0),
        limit: u32::try_from(PAGE_LARGE).unwrap_or(u32::MAX),
    }
}

/// Whether `event` is a digest, for [`Session::on_activity`].
pub(super) const fn activity(event: Option<&Event>) -> Option<&ChannelActivity> {
    match event {
        Some(Event::ChannelActivity(a)) => Some(a),
        _ => None,
    }
}
