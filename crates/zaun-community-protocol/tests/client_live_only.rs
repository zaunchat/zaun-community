//! `SessionConfig::live_only` (a hosted bot's session): history is never delivered as new.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::client_host as fixture;

use fixture::*;
use serde_json::{Value, json};
use zaun_community_protocol::client::{ClientEvent, Session};
use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::object::{ChannelCursor, Cursors};
use zaun_community_protocol::ids::{ChannelId, CommunityId};

const CHANNEL: &str = "AwMDAwMDAwMDAwMDAwMDAw";

fn channel() -> ChannelId {
    ChannelId::from_b64(CHANNEL).unwrap()
}

fn msg(c: CommunityId, seq: u64) -> Value {
    let body = json!({ "message_id": "BQUFBQUFBQUFBQUFBQUFBQ" });
    event_value(
        c,
        "channel",
        Some(seq),
        Some(CHANNEL),
        "message.deleted",
        body,
    )
}

fn live(host: &mut FakeHost) -> (Session, CommunityId) {
    let g = make_genesis();
    let mut config = config(Some(g.community_id()));
    config.live_only = true;
    (bound_with(host, &g, Session::new(config)), g.community_id())
}

#[test]
fn an_untracked_channel_starts_at_its_first_live_event() {
    let mut host = FakeHost::new();
    let (mut s, c) = live(&mut host);
    // Seq 80 on a channel the session never tracked: no gap, no resume reading 1..79.
    let e = feed(&mut s, whole(&msg(c, 80)), NOW);
    assert_eq!(sequences(&e), [80], "{e:?}");
    assert!(!e.iter().any(|e| matches!(e, ClientEvent::Gap(_))));
    assert!(host.take(&mut s).iter().all(|e| e.kind != "sync.resume"));
    assert_eq!(s.cursors().channel(&channel()), Some(80));
    // The same event again (a replay) is a duplicate.
    assert!(sequences(&feed(&mut s, whole(&msg(c, 80)), NOW)).is_empty());
}

#[test]
fn without_live_only_the_same_event_reads_the_history() {
    let (mut host, mut s, c) = bound_setup();
    let e = feed(&mut s, whole(&msg(c, 80)), NOW);
    assert!(matches!(e[..], [ClientEvent::Gap(_)]), "{e:?}");
    assert!(host.take(&mut s).iter().any(|e| e.kind == "sync.resume"));
}

#[test]
fn a_new_channel_in_a_resume_starts_at_its_head() {
    let mut host = FakeHost::new();
    let (mut s, c) = live(&mut host);
    feed(&mut s, whole(&member_event(c, 1)), NOW);
    feed(&mut s, whole(&member_event(c, 3)), NOW);
    let resume = host.take(&mut s).remove(0);
    let page = json!({ "member": { "events": [member_event(c, 2)], "has_more": false },
        "new": [{ "channel_id": CHANNEL, "head_seq": 80, "floor": 0 }] });
    let e = feed(&mut s, host.ok(resume.request_id.unwrap(), &page), NOW);
    assert_eq!(sequences(&e), [2, 3]);
    assert_eq!(s.cursors().channel(&channel()), Some(80));
    // Nothing is read below the head.
    assert!(
        host.take(&mut s)
            .iter()
            .all(|e| e.kind != "sync.resume" && e.kind != "sync.events")
    );
    assert_eq!(sequences(&feed(&mut s, whole(&msg(c, 81)), NOW)), [81]);
}

#[test]
fn seeded_cursors_catch_up_only_after_them() {
    // A restarted bot: its cursors come back from where it left off (the host persists them).
    let mut host = FakeHost::new();
    let (mut s, c) = live(&mut host);
    s.cursors_mut().seed(&Cursors {
        member: 36,
        channels: vec![ChannelCursor {
            channel_id: channel(),
            seq: 80,
        }],
    });
    // The live events that follow are contiguous: no gap, no resume from 0.
    assert_eq!(
        sequences(&feed(&mut s, whole(&member_event(c, 37)), NOW)),
        [37]
    );
    assert_eq!(sequences(&feed(&mut s, whole(&msg(c, 81)), NOW)), [81]);
    // Old events arriving again are duplicates.
    assert!(sequences(&feed(&mut s, whole(&msg(c, 5)), NOW)).is_empty());
    assert!(sequences(&feed(&mut s, whole(&member_event(c, 2)), NOW)).is_empty());
    // A gap resumes from the seeded cursor, not from 0.
    feed(&mut s, whole(&msg(c, 84)), NOW);
    let resume = host.take(&mut s).remove(0);
    let Command::SyncResume(body) = Command::parse(&resume.kind, resume.body.get()).unwrap() else {
        panic!("{}", resume.kind)
    };
    assert_eq!(body.member_after, 37);
    assert_eq!(body.channels[0].after, 81);
}

#[test]
fn an_unrepairable_stream_goes_on_live() {
    let mut host = FakeHost::new();
    let (mut s, c) = live(&mut host);
    feed(&mut s, whole(&member_event(c, 4)), NOW);
    let resume = host.take(&mut s).remove(0);
    let page = json!({ "resync": [{ "stream": "member" }] });
    let e = feed(&mut s, host.ok(resume.request_id.unwrap(), &page), NOW);
    assert_eq!(sequences(&e), [4], "{e:?}");
    assert_eq!(s.cursors().member(), 4);
}
