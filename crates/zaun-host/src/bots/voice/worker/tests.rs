#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use crossbeam_channel::{Receiver, unbounded};
use zaun_bot_runtime::{
    Capabilities, HttpConfig, VoiceNotice, VoiceOp, VoiceReply, VoiceSource, VoiceState,
    VoiceStatus, VoiceTrack,
};
use zaun_community_engine::clock::SystemClock;
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::{BotId, ChannelId, CommunityId, MemberId};
use zaun_voice::{AudioPlayerEvent, TrackEndReason};

use super::{VoiceSetup, Worker};
use crate::bots::voice::link::SessionLink;

/// A worker in a channel (no stay: the calls under test never reach the host), and the
/// notices it gives the bot. Tracks are Ogg bytes, so nothing is fetched.
fn worker() -> (Worker, Receiver<(BotId, VoiceNotice)>) {
    let bot = BotId::from_bytes([1; 16]);
    let (notices, heard) = unbounded();
    let setup = VoiceSetup {
        bot,
        community: CommunityId::from_bytes([2; 32]),
        me: MemberId::from_bytes([3; 16]),
        key: SecretKey::generate().unwrap(),
        http: Arc::new(HttpConfig::default()),
        caps: Capabilities::default(),
        clock: Arc::new(SystemClock),
        direct: false,
        notices,
        ogg_budget: 10,
    };
    let link = Arc::new(SessionLink {
        bot,
        tx: unbounded().0,
    });
    let mut w = Worker::new(setup, link, Arc::new(Mutex::new(None))).unwrap();
    w.channel = Some(ChannelId::from_bytes([4; 16]));
    (w, heard)
}

fn track(title: &str) -> VoiceTrack {
    VoiceTrack {
        source: VoiceSource::Ogg(Vec::new()),
        title: Some(title.to_owned()),
    }
}

fn state(w: &mut Worker) -> VoiceState {
    match w.op(VoiceOp::State).unwrap() {
        VoiceReply::State(s) => s,
        other => panic!("{other:?}"),
    }
}

fn current_id(w: &Worker) -> u64 {
    w.queue.current.as_ref().unwrap().0
}

fn heard(rx: &Receiver<(BotId, VoiceNotice)>) -> Vec<VoiceNotice> {
    rx.try_iter().map(|(_, n)| n).collect()
}

#[test]
fn skip_and_stop_show_in_the_same_call() {
    let (mut w, _) = worker();
    w.op(VoiceOp::Play(track("a"))).unwrap();
    w.op(VoiceOp::Enqueue(track("b"))).unwrap();
    w.op(VoiceOp::Enqueue(track("c"))).unwrap();
    // A track handed to the player has not started: no position or length yet.
    let s = state(&mut w);
    assert_eq!(s.current.as_deref(), Some("a"));
    assert_eq!((s.position_ms, s.duration_ms), (0, None));

    w.op(VoiceOp::Skip).unwrap();
    let s = state(&mut w);
    assert_eq!(
        s.current.as_deref(),
        Some("b"),
        "skip shows the next track at once"
    );
    assert_eq!(s.queued, [Some("c".to_owned())]);
    assert_eq!(s.position_ms, 0);

    w.op(VoiceOp::Stop).unwrap();
    let s = state(&mut w);
    assert_eq!(s.status, VoiceStatus::Idle);
    assert_eq!(s.current, None);
    assert!(s.queued.is_empty());
}

#[test]
fn skipping_the_last_track_ends_the_queue_after_its_track_end() {
    let (mut w, rx) = worker();
    w.op(VoiceOp::Play(track("a"))).unwrap();
    let id = current_id(&w);
    w.op(VoiceOp::Skip).unwrap();
    let s = state(&mut w);
    assert_eq!((s.status, s.current), (VoiceStatus::Idle, None));
    assert!(
        heard(&rx).is_empty(),
        "the bot hears it when the player ends the track"
    );
    // The player then reports the skip: track-end, then queue-ended, once.
    w.player_event(AudioPlayerEvent::TrackEnd {
        title: Some("a".to_owned()),
        id,
        reason: TrackEndReason::Skipped,
    });
    assert_eq!(
        heard(&rx),
        [
            VoiceNotice::TrackEnd(Some("a".to_owned())),
            VoiceNotice::QueueEnded
        ]
    );
}

#[test]
fn a_skip_to_the_next_track_tells_the_bot_one_track_end() {
    let (mut w, rx) = worker();
    w.op(VoiceOp::Play(track("a"))).unwrap();
    let a = current_id(&w);
    w.op(VoiceOp::Enqueue(track("b"))).unwrap();
    w.op(VoiceOp::Skip).unwrap();
    let b = current_id(&w);
    // The player replaces a with b.
    w.player_event(AudioPlayerEvent::TrackEnd {
        title: Some("a".to_owned()),
        id: a,
        reason: TrackEndReason::Replaced,
    });
    w.player_event(AudioPlayerEvent::TrackStart {
        title: Some("b".to_owned()),
        id: b,
    });
    assert_eq!(
        heard(&rx),
        [
            VoiceNotice::TrackEnd(Some("a".to_owned())),
            VoiceNotice::TrackStart(Some("b".to_owned()))
        ]
    );
    assert_eq!(current_id(&w), b, "the stale end changes nothing");
    assert_eq!(w.starting, None);
}

#[test]
fn a_track_started_after_skipping_the_last_one_cancels_queue_ended() {
    for then in [VoiceOp::Enqueue(track("b")), VoiceOp::Stop] {
        let (mut w, rx) = worker();
        w.op(VoiceOp::Play(track("a"))).unwrap();
        let a = current_id(&w);
        w.op(VoiceOp::Skip).unwrap();
        w.op(then).unwrap();
        w.player_event(AudioPlayerEvent::TrackEnd {
            title: Some("a".to_owned()),
            id: a,
            reason: TrackEndReason::Skipped,
        });
        assert_eq!(heard(&rx), [VoiceNotice::TrackEnd(Some("a".to_owned()))]);
    }
}

#[test]
fn a_bot_moved_by_a_moderator_joins_the_destination_and_keeps_its_queue() {
    use zaun_community_protocol::event::VoiceLeftReason;
    let (mut w, rx) = worker();
    w.op(VoiceOp::Play(track("a"))).unwrap();
    w.op(VoiceOp::Enqueue(track("b"))).unwrap();
    let to = ChannelId::from_bytes([5; 16]);
    w.stay_event(zaun_voice::VoiceEvent::Ended {
        reason: Some(VoiceLeftReason::Moved),
        moved_to: Some(to),
    });
    // The join of the destination is due at once; nothing ended for the bot.
    assert_eq!(w.recovery.due(w.setup.clock.now_ms()), Some(to));
    assert!(heard(&rx).is_empty());
    let s = state(&mut w);
    assert_eq!(s.current.as_deref(), Some("a"));
    assert_eq!(s.queued, [Some("b".to_owned())]);
    assert_eq!(w.channel, Some(to));
}

#[test]
fn ogg_tracks_held_at_once_stay_within_the_budget() {
    let (mut w, _) = worker();
    let ogg = |n: usize| VoiceTrack {
        source: VoiceSource::Ogg(vec![0; n]),
        title: None,
    };
    w.op(VoiceOp::Play(ogg(4))).unwrap();
    w.op(VoiceOp::Enqueue(ogg(5))).unwrap();
    // 4 playing + 5 queued + 2 is over 10.
    let refused = w.op(VoiceOp::Enqueue(ogg(2))).unwrap_err();
    assert!(refused.contains("limit_reached"), "{refused}");
    // Playing replaces the current track: 5 queued + 5 fits.
    w.op(VoiceOp::Play(ogg(5))).unwrap();
    assert!(w.op(VoiceOp::Play(ogg(6))).is_err());
    // An empty track holds nothing.
    w.op(VoiceOp::Enqueue(track("named"))).unwrap();
}
