//! Coalescing queued events into `events` batches (specification §10.5) within the window.

use zaun_community_protocol::framing::{WHOLE_PREFIX, escaped_len};

use crate::conn::{ConnState, Queued};
use crate::transport::{Effects, Outbound};

/// Sends batches while the window has room: each batch takes queued events in order while its
/// JSON fits one transport message, measured as the frame encoder does ([`escaped_len`]); at
/// least one event, which may then be fragmented. A batch that does not fit the remaining
/// window waits in the queue until an ack frees room (a queue past `QUEUE_MAX` stalls); with
/// no room at all, nothing is built. Returns the batches built.
///
/// Called by the engine's pass for the connections touched since the last one
/// (`engine/settle.rs`): a queue only moves when events are queued or an ack, a resume or a
/// new session frees the window, and each of those touches the connection.
// SPEC: §10.5 coalesces "for up to 100 ms"; the engine is sans-IO and drains after every
// input, so a batch holds what is queued at that moment.
pub(crate) fn flush(conn: &mut ConnState, budget: usize, now: u64, out: &mut Effects) -> u64 {
    let Some((community, _)) = conn.binding else {
        conn.flow.queue.clear();
        return 0;
    };
    let head = format!(
        r#"{{"v":1,"type":"events","community_id":"{}","body":{{"events":["#,
        community.to_b64()
    );
    let tail = "]}}";
    let room = budget.saturating_sub(WHOLE_PREFIX.len() + escaped_len(&head) + tail.len());
    let mut built = 0;
    while conn.pushable(now)
        && conn.quantum_safe()
        && !conn.flow.queue.is_empty()
        && conn.flow.fits(1)
    {
        built += 1;
        let mut taken: Vec<Queued> = Vec::new();
        let mut size = 0;
        while let Some(next) = conn.flow.queue.front() {
            let extra = escaped_len(&next.json) + usize::from(!taken.is_empty());
            if !taken.is_empty() && size + extra > room {
                break;
            }
            size += extra;
            if let Some(item) = conn.flow.queue.pop_front() {
                taken.push(item);
            }
        }
        let events: Vec<&str> = taken.iter().map(|q| &*q.json).collect();
        let json = format!("{head}{}{tail}", events.join(","));
        let messages = crate::pipeline::frame(&json, budget);
        let cost = u32::try_from(messages.len()).unwrap_or(u32::MAX);
        if !conn.flow.fits(cost) {
            for item in taken.into_iter().rev() {
                conn.flow.queue.push_front(item);
            }
            return built;
        }
        let member_seq = taken.iter().filter_map(|q| q.member_seq).max();
        let channels = taken.iter().filter_map(|q| q.channel).collect();
        out.send.extend(messages.into_iter().map(|text| Outbound {
            to: conn.tref.clone(),
            text,
        }));
        conn.flow.record(cost, member_seq, channels, now);
    }
    built
}
