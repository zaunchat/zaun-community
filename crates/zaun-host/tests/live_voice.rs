//! Voice over the live transport (specification §8.12): the real `zaun-host` process, an
//! owner and a member over a **local** smp-server only. Both join a voice channel with key
//! packages of the media layer's real size (4 680 bytes, so the join response is
//! fragmented), then the owner relays a sealed WebRTC offer (`voice.signal`) and an epoch of
//! keys (`voice.keys`: a 5 468-byte sender-keys message and a 1 168-byte wrapped key) to the
//! member. Media itself never passes through the host.
//!
//! ```sh
//! export ZAUN_LIVE_SMP=$(scripts/local-smp/smp-server.sh start)   # smp://…@127.0.0.1:PORT
//! cargo test -p zaun-host --test it live_voice:: -- --ignored --nocapture
//! ```
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::e2e;

use e2e::flow::{answer, create, hello, invite, redeem, send, session};
use e2e::host_proc::HostProc;
use e2e::peer::Peer;
use e2e::report::Report;
use e2e::{local_smp, run_dir, wait};
use serde_json::json;
use zaun_community_protocol::b64;
use zaun_community_protocol::client::owner::{self, HostInfo};
use zaun_community_protocol::client::{ClientEvent, Dialled, ExpectedHost, SessionConfig, member};
use zaun_community_protocol::command::{channel, voice};
use zaun_community_protocol::crypto;
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};

fn bytes(n: usize, seed: u8) -> String {
    b64::encode(&(0..n).map(|i| (i as u8) ^ seed).collect::<Vec<_>>())
}

fn events(peer: &Peer, pick: impl Fn(&Event) -> bool) -> Vec<Event> {
    peer.inbox
        .iter()
        .filter_map(|(_, e)| match e {
            ClientEvent::Event(r) if pick(&r.event) => Some(r.event.clone()),
            _ => None,
        })
        .collect()
}

fn join(peer: &mut Peer, c: CommunityId, ch: ChannelId, seed: u8) -> voice::Joined {
    let body: voice::Join =
        serde_json::from_value(json!({"key_package": bytes(4_680, seed)})).unwrap();
    let sent = send(peer, &body, Some(c), Some(ch));
    let (_, r) = answer(&mut [peer], 0, &sent, 90);
    r.decode::<voice::Join>()
        .unwrap_or_else(|e| panic!("voice.join: {e:?}"))
}

#[test]
#[ignore = "needs a local smp-server: set ZAUN_LIVE_SMP (scripts/local-smp)"]
fn two_participants_join_and_relay_signalling_and_keys_over_a_local_relay() {
    let Some(smp) = local_smp() else {
        eprintln!("ZAUN_LIVE_SMP is not set; skipping");
        return;
    };
    let run = run_dir();
    let report = Report::new(&run);
    let root = owner::generate_root_key().unwrap();
    let recovery = owner::generate_recovery_key().unwrap();
    let next = crypto::next_root_hash(&recovery.public_key());
    let community = crypto::community_id(&root.public_key(), &next);
    let mut host = HostProc::init(&run.join("host"), &smp, community);
    let (_, host_key) = host.id();
    let (address, _) = host.start();

    let mut expected = SessionConfig::new(ExpectedHost::Key(host_key.clone()), None);
    expected.dialled = Dialled::Address(address.clone());
    let mut owner = Peer::start("Owner", run.join("owner"), &smp, session(expected));
    owner.connect(&address);
    hello(&mut owner, 90);
    let info = HostInfo::new(host_key, vec![address.clone()]);
    let owner_key = member::generate_member_key().unwrap();
    create(&mut owner, &root, &recovery, &owner_key, &info);
    let link = invite(&mut owner, community);
    let mut m = Peer::start(
        "Member",
        run.join("m"),
        &smp,
        session(link.session_config()),
    );
    m.connect(&link.host_address);
    redeem(&mut m, &link, "Member");
    let member_id: MemberId = m.session.binding().unwrap().member_id;

    let body: channel::Create =
        serde_json::from_value(json!({"kind": {"t": "voice"}, "name": "Lounge"})).unwrap();
    let sent = send(&mut owner, &body, Some(community), None);
    let (_, r) = answer(&mut [&mut owner], 0, &sent, 60);
    let ch = r.decode::<channel::Create>().unwrap().channel_id;

    let t0 = e2e::now_ms();
    let first = join(&mut owner, community, ch, 1);
    let owner_join_ms = e2e::now_ms() - t0;
    assert_eq!(first.participants.len(), 1);
    let t0 = e2e::now_ms();
    let second = join(&mut m, community, ch, 2);
    let member_join_ms = e2e::now_ms() - t0;
    assert_eq!(second.participants.len(), 2);
    assert_eq!(
        second.participants[0].key_package.as_ref().unwrap().len(),
        4_680,
        "the owner's key package arrives whole"
    );
    let response_texts = m.raw_in.len();

    // The owner hears the member join, with its key package.
    wait(&mut [&mut owner, &mut m], 60, "voice.joined", |p| {
        !events(p[0], |e| matches!(e, Event::VoiceJoined(_))).is_empty()
    });
    let joined = events(&owner, |e| matches!(e, Event::VoiceJoined(_)));
    let Event::VoiceJoined(j) = &joined[0] else {
        unreachable!()
    };
    assert_eq!(j.participant.member_id, member_id);
    assert_eq!(j.participant.key_package.as_ref().unwrap().len(), 4_680);

    // A WebRTC offer (2 500 bytes of SDP, sealed and signed), then an epoch of keys, relayed
    // to the member only.
    let offer = bytes(2_500 + crypto::voice::SIGNAL_OVERHEAD, 3);
    let body: voice::Signal = serde_json::from_value(json!({
        "to": member_id, "voice_session": second.voice_session, "data": offer,
    }))
    .unwrap();
    let t0 = e2e::now_ms();
    send(&mut owner, &body, Some(community), None);
    wait(&mut [&mut owner, &mut m], 60, "voice.signal", |p| {
        !events(p[1], |e| matches!(e, Event::VoiceSignal(_))).is_empty()
    });
    let signal_ms = e2e::now_ms() - t0;
    let body: voice::Keys = serde_json::from_value(json!({
        "epoch": 1, "sender_keys": bytes(5_468, 4),
        "keys": [{"to": member_id, "wrapped": bytes(1_168, 5)}],
    }))
    .unwrap();
    let t0 = e2e::now_ms();
    send(&mut owner, &body, Some(community), None);
    wait(&mut [&mut owner, &mut m], 60, "voice.keys", |p| {
        !events(p[1], |e| matches!(e, Event::VoiceKeys(_))).is_empty()
    });
    let keys_ms = e2e::now_ms() - t0;
    let got = events(&m, |e| matches!(e, Event::VoiceKeys(_)));
    let Event::VoiceKeys(k) = &got[0] else {
        unreachable!()
    };
    assert_eq!(
        (k.sender_keys.len(), k.wrapped.len(), k.epoch),
        (5_468, 1_168, 1)
    );
    assert_eq!(k.voice_session, first.voice_session);

    report.line(format!(
        "voice: owner join {owner_join_ms} ms, member join {member_join_ms} ms \
         ({response_texts} texts received so far), signal relayed in {signal_ms} ms, \
         keys relayed in {keys_ms} ms"
    ));
    eprintln!(
        "voice: owner join {owner_join_ms} ms, member join {member_join_ms} ms, signal \
         {signal_ms} ms, keys {keys_ms} ms"
    );
    owner.go_offline();
    m.go_offline();
    host.kill();
}
