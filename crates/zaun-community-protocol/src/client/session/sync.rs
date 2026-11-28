//! Applying `sync.resume` and `sync.events` pages to the cursors (§10.2, §10.3, §10.6).

use serde_json::value::RawValue;

use super::Session;
use super::receive::deliver;
use crate::client::cursors::{Held, Key};
use crate::client::inbound::page_events;
use crate::client::pending::Pending;
use crate::client::{ClientEvent, ProtocolError, decode_response};
use crate::command::object::Stream;
use crate::command::sync;
use crate::envelope::{ErrorBody, parse_command};
use crate::error_code::ErrorCode;

impl Session {
    /// Applies a `sync.resume` response. `has_more`, or a `new` channel ahead of its floor,
    /// queues a follow-up resume. Otherwise a gap that remains in a stream this request named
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
            more |= member.has_more;
        }
        for channel in &page.channels {
            self.ingest(&channel.events, out);
            more |= channel.has_more;
        }
        for id in &page.hidden {
            self.cursors.remove_channel(id);
        }
        for head in &page.new {
            let key = Key::Channel(head.channel_id);
            release(self.cursors.raise(key, head.floor), out);
            more |= head.head_seq > self.cursors.channel(&head.channel_id).unwrap_or(0);
        }
        for resync in &page.resync {
            self.resync(resync.stream, resync.channel_id, out);
        }
        if more {
            self.gap_pending = true;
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
            self.gap_pending = true;
        } else if key == Key::Member {
            if self.cursors.gap_keys().contains(&key) {
                self.resync(Stream::Member, None, out);
            }
        } else {
            release(self.cursors.skip_gap(key), out);
        }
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
        match (stream, channel_id) {
            (Stream::Member, _) => self.cursors.drop_held(Key::Member),
            (Stream::Channel, Some(id)) => self.cursors.drop_held(Key::Channel(id)),
            _ => return,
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
