//! `sync.ack` in memory (specification §10.5, `schema.md` `delivery_state`): channel ids are
//! never stored, and the member cursor is written at most every 30 s and when the
//! connection closes.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::count;
use serde_json::json;
use support::{Net, community, ok};
use zaun_community_engine::transport::Inbound;
use zaun_community_protocol::ids::{ChannelId, RequestId};

fn stored(net: &Net, member: &support::Client) -> i64 {
    let conn = rusqlite::Connection::open(&net.path).unwrap();
    conn.query_row(
        "SELECT acked_member_seq FROM delivery_state WHERE member_id = ?1",
        [member.member.unwrap().as_bytes()],
        |r| r.get(0),
    )
    .unwrap()
}

#[test]
fn channel_ids_that_were_never_sent_are_not_kept() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Ids", 0);
    let channels: Vec<_> = (0..100u8)
        .map(|i| json!({"channel_id": ChannelId::from_bytes([i; 16]), "seq": 5}))
        .collect();
    let body = json!({"member": 0, "channels": channels});
    for _ in 0..3 {
        let rid = RequestId::random().unwrap();
        let text = f
            .owner
            .envelope("sync.ack", rid, f.owner.community, None, &body);
        f.owner.send_text(&mut net, &text);
        assert!(
            f.owner.take_response(rid).is_none(),
            "a successful ack is not answered"
        );
    }
    net.advance(60_000);
    assert_eq!(
        count(
            &net,
            "SELECT count(*) FROM delivery_state WHERE length(acked_channels) > 0"
        ),
        0
    );
}

#[test]
fn the_member_cursor_is_written_every_thirty_seconds_and_at_close() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Cursor", 1);
    for i in 0..3 {
        let body = json!({"kind": {"t": "text"}, "name": format!("c{i}")});
        ok(&f.owner.call(&mut net, "channel.create", None, body));
    }
    let m = &mut f.members[0];
    m.pull(&mut net);
    let acked = m
        .events
        .iter()
        .filter(|e| e["stream"] == "member")
        .filter_map(|e| e["sequence"].as_u64())
        .max()
        .unwrap();
    let before = stored(&net, m);
    ok(&m.ack(&mut net));
    assert_eq!(stored(&net, m), before, "not written on the ack itself");
    net.advance(30_000);
    assert_eq!(stored(&net, m), acked as i64);

    ok(&f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({"kind": {"t": "text"}, "name": "d"}),
    ));
    let m = &mut f.members[0];
    m.pull(&mut net);
    ok(&m.ack(&mut net));
    assert_eq!(stored(&net, m), acked as i64);
    net.feed(Inbound::Closed(m.tref.clone()));
    assert!(
        stored(&net, m) > acked as i64,
        "written when the connection closed"
    );
}

#[test]
fn an_event_the_member_read_past_while_it_was_queued_is_covered() {
    use zaun_community_engine::conn::{Flow, Queued};
    let mut flow = Flow::new(48);
    flow.start_session(0);
    let ch = ChannelId::from_bytes([1; 16]);
    flow.queue.push_back(Queued {
        json: "{}".into(),
        member_seq: None,
        channel: Some((ch, 45)),
        urgent: false,
    });
    // The member read the channel to 50 with `sync.events` and acks it; 45 is still queued.
    flow.ack(0, &[(ch, 50)], 1);
    flow.queue.clear();
    flow.record(1, None, vec![(ch, 45)], 2);
    // Its later acks carry no news of the channel, yet free the message.
    flow.ack(0, &[], 3);
    assert_eq!(flow.used(), 0);
    // An id never sent is not kept: a later event of it waits for its own ack.
    let other = ChannelId::from_bytes([2; 16]);
    flow.ack(0, &[(other, 99)], 4);
    flow.record(1, None, vec![(other, 7)], 5);
    flow.ack(0, &[], 6);
    assert_eq!(flow.used(), 1);
}
