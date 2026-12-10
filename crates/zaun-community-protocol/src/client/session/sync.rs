//! Applying `sync.resume` and `sync.events` pages to the cursors (§10.2, §10.3, §10.6).

use serde_json::value::RawValue;

use super::Session;
use super::receive::deliver;
use crate::client::cursors::{Held, Key};
use crate::client::inbound::page_events;
use crate::client::pending::{Origin, Pending};
use crate::client::{ClientEvent, ProtocolError, decode_response};
use crate::command::object::Stream;
use crate::command::sync;
use crate::envelope::{ErrorBody, parse_command};
use crate::error_code::ErrorCode;
use crate::limits::PAGE_LARGE;

impl Session {
    /// Applies a `sync.resume` response. A stream with `has_more` (the host stops at 50
    /// events or at its byte budget, possibly before the first) continues with `sync.events`
    /// from its cursor (§10.3); a `new` channel ahead of its floor queues a follow-up resume.
    /// Otherwise a gap that remains in a stream this request named
    /// cannot be filled: the member stream (gapless and recoverable, §9.1) is reported as
    /// [`ClientEvent::ResyncRequired`]; a channel gap is skipped.
    ///
    /// SPEC: §10.2 says members without `READ_MESSAGE_HISTORY` "cannot repair gaps" and
    /// clients "MUST NOT treat such gaps as errors", without saying how the host signals it.
    /// A channel named in the request, answered without `has_more` and still gapped, is read
    /// as that case: the cursor jumps to the first held event.
    pub(super) fn on_resumed(
        &mut self,
        pending: &Pending,
        body: &RawValue,
        out: &mut Vec<ClientEvent>,
    ) {
        let request = parse_command(&pending.text, None)
            .ok()
            .and_then(|c| serde_json::from_str::<sync::Resume>(c.body.get()).ok());
        let (Some(request), Ok(page)) = (request, decode_response::<sync::Resume>(body)) else {
            out.push(ClientEvent::ProtocolError(ProtocolError::MalformedEnvelope));
            return;
        };
        for f in &page.floors {
            release(self.cursors.raise(Key::Channel(f.channel_id), f.floor), out);
        }
        let mut more = false;
        if let Some(member) = &page.member {
            self.ingest(&member.events, out);
            if member.has_more {
                self.follow_up(Key::Member);
                more = true;
            }
        }
        for channel in &page.channels {
            self.ingest(&channel.events, out);
            if channel.has_more {
                self.follow_up(Key::Channel(channel.channel_id));
                more = true;
            }
        }
        for id in &page.hidden {
            self.cursors.remove_channel(id);
        }
        let mut new_ahead = false;
        for head in &page.new {
            let id = head.channel_id;
            // A live consumer starts a channel it never tracked at its head, not its floor.
            let start = if self.config.live_only && self.cursors.channel(&id).is_none() {
                head.head_seq.max(head.floor)
            } else {
                head.floor
            };
            release(self.cursors.raise(Key::Channel(id), start), out);
            self.cursors.note_head(id, head.head_seq);
            // A channel in the background is read once viewed (§10.5); any other now.
            new_ahead |= !self.cursors.in_background(id) && self.cursors.behind(&id);
        }
        for resync in &page.resync {
            self.resync(resync.stream, resync.channel_id, out);
        }
        if new_ahead {
            self.gap_pending = true;
        }
        if more || new_ahead {
            return;
        }
        let gaps = self.cursors.gap_keys();
        if page.member.is_some() && gaps.contains(&Key::Member) {
            self.resync(Stream::Member, None, out);
        }
        for channel in &request.channels {
            let key = Key::Channel(channel.channel_id);
            if gaps.contains(&key) {
                release(self.cursors.skip_gap(key), out);
            }
        }
    }

    /// Applies a `sync.events` response; the stream comes from the request's own body.
    pub(super) fn on_events_page(
        &mut self,
        pending: &Pending,
        body: &RawValue,
        out: &mut Vec<ClientEvent>,
    ) {
        let request = parse_command(&pending.text, None)
            .ok()
            .and_then(|c| serde_json::from_str::<sync::Events>(c.body.get()).ok());
        let (Some(request), Ok(page)) = (request, decode_response::<sync::Events>(body)) else {
            out.push(ClientEvent::ProtocolError(ProtocolError::MalformedEnvelope));
            return;
        };
        let key = match (request.stream, request.channel_id) {
            (Stream::Channel, Some(id)) => Key::Channel(id),
            _ => Key::Member,
        };
        if let Some(floor) = page.floor {
            release(self.cursors.raise(key, floor), out);
        }
        self.ingest(&page.events, out);
        if page.has_more {
            // A page the session asked for continues the same way; one the application
            // asked for is completed by a resume.
            if pending.origin == Origin::Resume {
                self.follow_up(key);
            } else {
                self.gap_pending = true;
            }
        } else if key == Key::Member {
            if self.cursors.gap_keys().contains(&key) {
                self.resync(Stream::Member, None, out);
            }
        } else {
            release(self.cursors.skip_gap(key), out);
        }
    }

    /// Queues `sync.events` for `key` from its cursor (sent by `after_input`).
    fn follow_up(&mut self, key: Key) {
        let (stream, channel_id, after) = match key {
            Key::Member => (Stream::Member, None, self.cursors.member()),
            Key::Channel(id) => (
                Stream::Channel,
                Some(id),
                self.cursors.channel(&id).unwrap_or(0),
            ),
        };
        self.follow_ups.push(sync::Events {
            stream,
            channel_id,
            after,
            limit: u32::try_from(PAGE_LARGE).unwrap_or(u32::MAX),
        });
    }

    /// `RESYNC_REQUIRED` (§10.2): the caller rebuilds the stream and resets its cursor.
    pub(super) fn on_failure(&mut self, error: &ErrorBody, out: &mut Vec<ClientEvent>) {
        if error.code == ErrorCode::ResyncRequired
            && let Some(stream) = error.extras.stream
        {
            let stream = match stream {
                crate::envelope::Stream::Channel => Stream::Channel,
                crate::envelope::Stream::Member => Stream::Member,
                crate::envelope::Stream::Live => Stream::Live,
            };
            self.resync(stream, error.extras.channel_id, out);
        }
    }

    fn resync(
        &mut self,
        stream: Stream,
        channel_id: Option<crate::ids::ChannelId>,
        out: &mut Vec<ClientEvent>,
    ) {
        let key = match (stream, channel_id) {
            (Stream::Member, _) => Key::Member,
            (Stream::Channel, Some(id)) => Key::Channel(id),
            _ => return,
        };
        if self.config.live_only {
            // Nothing is rebuilt: the hole is accepted and the stream goes on live.
            release(self.cursors.skip_gap(key), out);
        } else {
            self.cursors.drop_held(key);
        }
        out.push(ClientEvent::ResyncRequired { stream, channel_id });
    }

    fn ingest(&mut self, raws: &[Box<RawValue>], out: &mut Vec<ClientEvent>) {
        let (events, errors) = page_events(raws);
        out.extend(errors.into_iter().map(ClientEvent::ProtocolError));
        for event in events {
            self.on_event(event, out);
        }
        // Gaps seen while applying a page are handled by the page's own follow-up rules.
        self.gap_pending = false;
    }
}

fn release(held: Vec<Held>, out: &mut Vec<ClientEvent>) {
    held.into_iter().for_each(|h| deliver(h, out));
}
