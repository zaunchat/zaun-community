//! Unit tests of the stay: joins, keys, signals and recovery.

use std::collections::BTreeSet;

use zaun_community_protocol::command::object::VoiceParticipant;
use zaun_community_protocol::command::object::{IcePolicy, Opaque};
use zaun_community_protocol::command::voice::{Joined, Keys as KeysBody};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::crypto::voice::VoiceError;
use zaun_community_protocol::event::{
    VoiceKeys, VoiceKeysRequest, VoiceLeft, VoiceLeftReason, VoiceSignal,
};
use zaun_community_protocol::ids::CommunityId;
use zaun_community_protocol::ids::{ChannelId, MemberId, VoiceSessionId};

use super::machine::*;
use crate::keys::{AddError, StayKeys};
use crate::pins::tests::Memory;
use crate::signal::Signal;

const C: CommunityId = CommunityId::from_bytes([1; 32]);
const CH: ChannelId = ChannelId::from_bytes([2; 16]);

struct Who {
    key: SecretKey,
    id: MemberId,
    session: VoiceSessionId,
    package: Vec<u8>,
}

/// A participant with its stay's keys, which go into the stay `stay` makes.
fn who(n: u8) -> (Who, StayKeys) {
    let key = SecretKey::generate().unwrap();
    let id = MemberId::from_bytes([n; 16]);
    let keys = StayKeys::new(key.clone(), C, CH, id, 0, Box::new(Memory::default())).unwrap();
    let w = Who {
        key,
        id,
        session: VoiceSessionId::from_bytes([n; 16]),
        package: keys.key_package(),
    };
    (w, keys)
}

fn participant(w: &Who) -> VoiceParticipant {
    VoiceParticipant {
        member_id: w.id,
        voice_session: w.session,
        key_package: Some(Opaque(w.package.clone())),
        member_public_key: Some(w.key.public_key()),
        self_mute: false,
        self_deaf: false,
        server_mute: false,
        server_deaf: false,
        can_speak: true,
        self_video: false,
        self_stream: false,
    }
}

/// `w` joins with everyone in `there` already in the channel.
fn join(w: &Who, keys: StayKeys, there: &[&Who], wall: u64) -> (Stay, Vec<Act>) {
    let mut participants: Vec<VoiceParticipant> = there.iter().map(|o| participant(o)).collect();
    participants.push(participant(w));
    let joined = Joined {
        channel_id: CH,
        voice_session: w.session,
        participants,
        ice_servers: Vec::new(),
        ice_policy: IcePolicy::Relay,
        mesh_max: 8,
        bitrate: 64_000,
    };
    let mut stay = Stay::new(w.id, &joined, keys, false, false, false);
    let acts = stay.begin(&joined, wall);
    (stay, acts)
}

fn keys_in(acts: &[Act]) -> Option<&KeysBody> {
    acts.iter().find_map(|a| match a {
        Act::Keys(k) => Some(k),
        _ => None,
    })
}

/// `from`'s `voice.keys` as the host hands it to `to`.
fn deliver(body: &KeysBody, from: &Who, to: &Who) -> HostInput {
    let mine = body.keys.iter().find(|k| k.to == to.id).unwrap();
    HostInput::Keys(VoiceKeys {
        from: from.id,
        voice_session: from.session,
        epoch: body.epoch,
        sender_keys: body.sender_keys.clone(),
        wrapped: mine.wrapped.clone(),
    })
}

/// The `Keyed` `from`'s stay told `to`, sealed by it, as the host relays it.
fn told(stay: &mut Stay, acts: &[Act], from: &Who, to: &Who) -> HostInput {
    let signal = acts
        .iter()
        .find_map(|a| match a {
            Act::Tell {
                session, signal, ..
            } if *session == to.session => Some(signal.clone()),
            _ => None,
        })
        .expect("a Keyed was told");
    assert!(matches!(signal, Signal::Keyed { .. }));
    HostInput::Signal(VoiceSignal {
        from: from.id,
        voice_session: from.session,
        data: Opaque(stay.seal_signal(&to.session, &signal).unwrap()),
    })
}

#[test]
fn a_new_epoch_seals_only_once_its_peer_said_it_has_the_keys() {
    let ((a, ka), (b, kb)) = (who(1), who(2));
    let (mut sa, acts) = join(&a, ka, &[], 0);
    assert!(keys_in(&acts).is_none(), "alone, nothing is sent");
    assert!(
        sa.seal(b"to nobody").is_some(),
        "alone, the epoch seals at once"
    );

    // b joins: each makes an epoch for the other and waits for it to be installed.
    let (mut sb, b_acts) = join(&b, kb, &[&a], 10);
    let a_acts = sa.on_host(HostInput::Joined(participant(&b)), 20);
    let (body_a, body_b) = (keys_in(&a_acts).unwrap(), keys_in(&b_acts).unwrap());
    assert!(!sa.sends_to(&b.session) && !sb.sends_to(&a.session));

    // a installs b's keys and says so; b seals for a from then on, and a opens it.
    let a_got = sa.on_host(deliver(body_b, &b, &a), 400);
    assert!(
        !sb.sends_to(&a.session),
        "nothing before a said it has the keys"
    );
    assert!(sb.on_host(told(&mut sa, &a_got, &a, &b), 900).is_empty());
    assert!(sb.sends_to(&a.session));
    let frame = sb.seal(b"from b").unwrap();
    assert_eq!(sa.open(&b.session, &frame, 950).unwrap().1, b"from b");

    // The other way round: a's epoch waits for b's word, its old one never reached b.
    let b_got = sb.on_host(deliver(body_a, &a, &b), 1_000);
    assert!(!sa.sends_to(&b.session));
    sa.on_host(told(&mut sb, &b_got, &b, &a), 1_500);
    assert!(sa.sends_to(&b.session));
    let frame = sa.seal(b"from a").unwrap();
    assert_eq!(sb.open(&a.session, &frame, 1_600).unwrap().1, b"from a");
}

#[test]
fn an_epoch_nobody_acknowledges_seals_after_the_wait() {
    let ((a, ka), (b, _)) = (who(1), who(2));
    let (mut sa, _) = join(&a, ka, &[], 0);
    sa.on_host(HostInput::Joined(participant(&b)), 100);
    assert_eq!(sa.next_deadline(), Some(100 + ACTIVATE_WITHIN_MS));
    assert!(sa.on_time(99 + ACTIVATE_WITHIN_MS).is_empty());
    assert!(!sa.sends_to(&b.session));
    sa.on_time(100 + ACTIVATE_WITHIN_MS);
    assert!(
        sa.sends_to(&b.session),
        "an older peer that never says so has the keys"
    );
    assert_eq!(sa.next_deadline(), None);
}

#[test]
fn a_join_waits_for_the_pending_epoch_and_a_leave_does_not() {
    let ((a, ka), (b, kb), (c, _)) = (who(1), who(2), who(3));
    let (mut sa, _) = join(&a, ka, &[], 0);
    let (mut sb, _) = join(&b, kb, &[&a], 0);
    let first = sa.on_host(HostInput::Joined(participant(&b)), 10);
    // c joins before b has a's keys: no second epoch yet.
    let later = sa.on_host(HostInput::Joined(participant(&c)), 20);
    assert!(keys_in(&later).is_none());
    // b's word seals the first epoch (for b only) and makes the next one, for b and c
    // (a second after the first: changes within it would wait for it, see below).
    let b_got = sb.on_host(deliver(keys_in(&first).unwrap(), &a, &b), 30);
    let next = sa.on_host(told(&mut sb, &b_got, &b, &a), 1_040);
    assert!(sa.sends_to(&b.session) && !sa.sends_to(&c.session));
    let to: Vec<MemberId> = keys_in(&next).unwrap().keys.iter().map(|k| k.to).collect();
    assert_eq!(to.len(), 2);
    // c leaves while that epoch is pending: the rekey without it does not wait.
    let left = sa.on_host(
        HostInput::Left(VoiceLeft {
            channel_id: CH,
            member_id: c.id,
            voice_session: c.session,
            reason: VoiceLeftReason::Left,
            moved_to: None,
        }),
        2_050,
    );
    let to: Vec<MemberId> = keys_in(&left).unwrap().keys.iter().map(|k| k.to).collect();
    assert_eq!(to, vec![b.id]);
}

fn left(w: &Who) -> HostInput {
    HostInput::Left(VoiceLeft {
        channel_id: CH,
        member_id: w.id,
        voice_session: w.session,
        reason: VoiceLeftReason::Left,
        moved_to: None,
    })
}

fn opens(stay: &mut Stay, from: &Who, frame: &[u8]) -> Option<Vec<u8>> {
    stay.open(&from.session, frame, 0).map(|(_, f)| f)
}

/// a, b and d in the channel with a's first epoch sealing; c joins and a makes the next
/// epoch for b, c and d, which b and d install. Returns the stays and that epoch.
fn three_hear_and_c_joins() -> (Vec<Who>, Stay, Stay, Stay, Stay, KeysBody) {
    let ((a, ka), (b, kb), (c, kc), (d, kd)) = (who(1), who(2), who(3), who(4));
    let (mut sa, first) = join(&a, ka, &[&b, &d], 0);
    let (mut sb, _) = join(&b, kb, &[&a, &d], 0);
    let (mut sd, _) = join(&d, kd, &[&a, &b], 0);
    let first = keys_in(&first).unwrap();
    for (s, w) in [(&mut sb, &b), (&mut sd, &d)] {
        let got = s.on_host(deliver(first, &a, w), 10);
        sa.on_host(told(s, &got, w, &a), 20);
    }
    assert!(sa.sends_to(&b.session) && sa.sends_to(&d.session));
    let frame = sa.seal(b"first").unwrap();
    assert_eq!(opens(&mut sb, &a, &frame).unwrap(), b"first");

    let (sc, _) = join(&c, kc, &[&a, &b, &d], 1_100);
    let joined = sa.on_host(HostInput::Joined(participant(&c)), 1_100);
    let next = keys_in(&joined).unwrap().clone();
    sd.on_host(deliver(&next, &a, &d), 1_200);
    (vec![a, b, c, d], sa, sb, sc, sd, next)
}

#[test]
fn a_leave_over_a_pending_epoch_its_hearers_have_does_not_cut_them_off() {
    let (w, mut sa, mut sb, mut sc, mut sd, next) = three_hear_and_c_joins();
    let (a, b, c, d) = (&w[0], &w[1], &w[2], &w[3]);
    let got = sb.on_host(deliver(&next, a, b), 1_200);
    sa.on_host(told(&mut sb, &got, b, a), 1_300);

    // d leaves before c said it has the pending epoch: a rekeys for b and c at once.
    let forced = sa.on_host(left(d), 2_400);
    let forced = keys_in(&forced).unwrap();
    assert!(!sa.sends_to(&d.session));
    // b installs it, its word still on the way: b keeps two of a's epochs, and the one a
    // seals with must be one of them.
    let got = sb.on_host(deliver(forced, a, b), 2_500);
    let frame = sa.seal(b"while b's word travels").unwrap();
    assert_eq!(
        opens(&mut sb, a, &frame).unwrap(),
        b"while b's word travels"
    );

    // b's word seals the new epoch: b hears it, the leaver opens nothing from then on,
    // and c, not yet keyed, gets nothing.
    sa.on_host(told(&mut sb, &got, b, a), 2_600);
    assert!(sa.sends_to(&b.session) && !sa.sends_to(&c.session));
    let frame = sa.seal(b"after d left").unwrap();
    assert_eq!(opens(&mut sb, a, &frame).unwrap(), b"after d left");
    assert!(
        opens(&mut sd, a, &frame).is_none(),
        "the leaver opens nothing"
    );

    // c says it has the keys and hears from then on.
    let got = sc.on_host(deliver(forced, a, c), 2_700);
    sa.on_host(told(&mut sc, &got, c, a), 2_800);
    assert!(sa.sends_to(&c.session));
    let frame = sa.seal(b"to b and c").unwrap();
    assert_eq!(opens(&mut sc, a, &frame).unwrap(), b"to b and c");
    assert_eq!(opens(&mut sb, a, &frame).unwrap(), b"to b and c");
    assert!(opens(&mut sd, a, &frame).is_none());
    assert_eq!(sa.next_deadline(), None);
}

#[test]
fn a_leave_over_a_pending_epoch_not_all_hearers_have_seals_on_their_word_alone() {
    let (w, mut sa, mut sb, mut sc, mut sd, next) = three_hear_and_c_joins();
    let (a, b, c, d) = (&w[0], &w[1], &w[2], &w[3]);
    // b installs the pending epoch, but d leaves before b's word reaches a.
    let late_word = sb.on_host(deliver(&next, a, b), 1_200);
    let forced = sa.on_host(left(d), 2_400);
    let forced = keys_in(&forced).unwrap();
    sa.on_host(told(&mut sb, &late_word, b, a), 2_450);
    let got = sb.on_host(deliver(forced, a, b), 2_500);

    // b's word on the forced epoch is enough: a does not wait for c, nor for the deadline.
    sa.on_host(told(&mut sb, &got, b, a), 2_600);
    assert!(sa.sends_to(&b.session) && !sa.sends_to(&c.session));
    let frame = sa.seal(b"after d left").unwrap();
    assert_eq!(opens(&mut sb, a, &frame).unwrap(), b"after d left");
    assert!(
        opens(&mut sd, a, &frame).is_none(),
        "the leaver opens nothing"
    );

    // c never says it has the keys (an older client): it hears after the wait.
    assert_eq!(sa.next_deadline(), Some(2_400 + ACTIVATE_WITHIN_MS));
    sc.on_host(deliver(forced, a, c), 2_700);
    assert!(sa.on_time(2_399 + ACTIVATE_WITHIN_MS).is_empty());
    assert!(!sa.sends_to(&c.session));
    sa.on_time(2_400 + ACTIVATE_WITHIN_MS);
    assert!(sa.sends_to(&c.session));
    assert_eq!(sa.next_deadline(), None);
    let frame = sa.seal(b"to c").unwrap();
    assert_eq!(opens(&mut sc, a, &frame).unwrap(), b"to c");
}

#[test]
fn a_joiner_that_leaves_before_its_epoch_seals_opens_nothing_after() {
    let ((a, ka), (b, kb), (c, kc)) = (who(1), who(2), who(3));
    let (mut sa, first) = join(&a, ka, &[&b], 0);
    let (mut sb, _) = join(&b, kb, &[&a], 0);
    let got = sb.on_host(deliver(keys_in(&first).unwrap(), &a, &b), 10);
    sa.on_host(told(&mut sb, &got, &b, &a), 20);
    // c joins, installs a's next epoch, and leaves before it seals; b had it too.
    let (mut sc, _) = join(&c, kc, &[&a, &b], 1_100);
    let joined = sa.on_host(HostInput::Joined(participant(&c)), 1_100);
    let next = keys_in(&joined).unwrap();
    let got = sb.on_host(deliver(next, &a, &b), 1_200);
    sa.on_host(told(&mut sb, &got, &b, &a), 1_300);
    sc.on_host(deliver(next, &a, &c), 1_200);
    let forced = sa.on_host(left(&c), 2_400);
    let forced = keys_in(&forced).unwrap();
    // The epoch c had never seals: what a seals now and later is closed to c.
    let frame = sa.seal(b"after c left").unwrap();
    assert!(
        opens(&mut sc, &a, &frame).is_none(),
        "the leaver opens nothing"
    );
    let got = sb.on_host(deliver(forced, &a, &b), 2_500);
    sa.on_host(told(&mut sb, &got, &b, &a), 2_600);
    let frame = sa.seal(b"to b").unwrap();
    assert_eq!(opens(&mut sb, &a, &frame).unwrap(), b"to b");
    assert!(opens(&mut sc, &a, &frame).is_none());
}

fn updated(w: &Who, f: impl FnOnce(&mut VoiceParticipant)) -> HostInput {
    let mut p = participant(w);
    p.key_package = None;
    p.member_public_key = None;
    f(&mut p);
    HostInput::Updated(p)
}

/// a and b, each keyed by the other and hearing.
fn keyed_pair() -> (Who, Who, Stay, Stay) {
    let ((a, ka), (b, kb)) = (who(1), who(2));
    let (mut sa, a_acts) = join(&a, ka, &[&b], 0);
    let (mut sb, _) = join(&b, kb, &[], 0);
    let b_acts = sb.on_host(HostInput::Joined(participant(&a)), 0);
    let got = sb.on_host(deliver(keys_in(&a_acts).unwrap(), &a, &b), 10);
    sa.on_host(told(&mut sb, &got, &b, &a), 20);
    let got = sa.on_host(deliver(keys_in(&b_acts).unwrap(), &b, &a), 10);
    sb.on_host(told(&mut sa, &got, &a, &b), 20);
    assert!(sa.sends_to(&b.session) && sb.sends_to(&a.session));
    (a, b, sa, sb)
}

const SDP: &str = "v=0\r\na=candidate:1 1 udp 1 192.0.2.7 4242 typ relay\r\n";

/// `data` as the host relays it to the stay, from `from`.
fn relayed(from: &Who, data: Vec<u8>) -> HostInput {
    HostInput::Signal(VoiceSignal {
        from: from.id,
        voice_session: from.session,
        data: Opaque(data),
    })
}

fn signals(acts: &[Act]) -> Vec<(VoiceSessionId, Signal)> {
    acts.iter()
        .filter_map(|a| match a {
            Act::Signal(s, signal) => Some((*s, signal.clone())),
            _ => None,
        })
        .collect()
}

fn warned(acts: &[Act]) -> bool {
    acts.iter()
        .any(|a| matches!(a, Act::Event(VoiceEvent::Warning(_))))
}

#[test]
fn signals_are_sealed_for_their_peer_and_nothing_else_is_taken() {
    let (a, b, mut sa, mut sb) = keyed_pair();
    let offer = Signal::Offer { sdp: SDP.into() };
    let sealed = sa.seal_signal(&b.session, &offer).unwrap();
    // The host sees neither the SDP nor the address in it.
    assert!(!sealed.windows(9).any(|w| w == b"192.0.2.7"));
    assert!(!sealed.windows(3).any(|w| w == b"v=0"));
    let acts = sb.on_host(relayed(&a, sealed.clone()), 30);
    assert_eq!(signals(&acts), vec![(a.session, offer.clone())]);
    // The same signal again (a retry relayed twice) is dropped without a word.
    assert!(sb.on_host(relayed(&a, sealed.clone()), 31).is_empty());
    // A plain signal, as the host could forge it, is refused and goes nowhere.
    let acts = sb.on_host(relayed(&a, offer.encode().unwrap()), 32);
    assert!(signals(&acts).is_empty() && warned(&acts));
    // Nor does a's signal to b open when the host says b sent it to a.
    let acts = sa.on_host(relayed(&b, sealed), 33);
    assert!(signals(&acts).is_empty() && warned(&acts));
    // Nobody else's session can be sealed to.
    let stranger = VoiceSessionId::from_bytes([9; 16]);
    assert!(sa.seal_signal(&stranger, &offer).is_err());
}

#[test]
fn an_early_signal_opens_once_its_sender_is_known_and_never_otherwise() {
    let ((a, ka), (b, kb), (c, kc)) = (who(1), who(2), who(3));
    let (mut sa, _) = join(&a, ka, &[], 0);
    // b joins and offers to a before a hears that b joined.
    let (mut sb, _) = join(&b, kb, &[&a], 10);
    let offer = Signal::Offer { sdp: SDP.into() };
    let sealed = sb.seal_signal(&a.session, &offer).unwrap();
    let keyed = sb
        .seal_signal(&a.session, &Signal::Keyed { epoch: 0 })
        .unwrap();
    assert!(sa.on_host(relayed(&b, sealed), 20).is_empty(), "kept");
    assert!(sa.on_host(relayed(&b, keyed), 21).is_empty(), "kept");
    let acts = sa.on_host(HostInput::Joined(participant(&b)), 30);
    assert_eq!(signals(&acts), vec![(b.session, offer.clone())]);
    assert!(!warned(&acts));

    // c's signal comes early, but the host then lists c under another member key: c is
    // skipped and its signal never opens.
    let (mut sc, _) = join(&c, kc, &[&a], 40);
    let sealed = sc.seal_signal(&a.session, &offer).unwrap();
    assert!(sa.on_host(relayed(&c, sealed), 50).is_empty());
    let mut swapped = participant(&c);
    swapped.member_public_key = Some(SecretKey::generate().unwrap().public_key());
    let acts = sa.on_host(HostInput::Joined(swapped), 60);
    assert!(signals(&acts).is_empty());
}

#[test]
fn a_deafened_peer_is_wrapped_nothing_and_gets_the_next_epoch_once_it_listens() {
    let ((a, ka), (b, kb)) = (who(1), who(2));
    let (mut sa, _) = join(&a, ka, &[], 0);
    // b joins deafened (as a hosted bot always does): a wraps it nothing and waits for
    // nothing, and its epoch seals at once.
    let mut deaf = participant(&b);
    deaf.self_deaf = true;
    let acts = sa.on_host(HostInput::Joined(deaf), 10);
    assert!(
        keys_in(&acts).is_none(),
        "nothing is wrapped to a deaf peer"
    );
    assert_eq!(sa.next_deadline(), None);
    assert!(!sa.sends_to(&b.session));

    // b undeafens: the next epoch is wrapped to it, and it hears once it has the keys.
    let (mut sb, _) = join(&b, kb, &[&a], 10);
    let acts = sa.on_host(updated(&b, |_| {}), 100);
    let body = keys_in(&acts).expect("an epoch for b").clone();
    assert_eq!(body.keys.len(), 1);
    let got = sb.on_host(deliver(&body, &a, &b), 200);
    sa.on_host(told(&mut sb, &got, &b, &a), 300);
    assert!(sa.sends_to(&b.session));
    let frame = sa.seal(b"to b").unwrap();
    assert_eq!(opens(&mut sb, &a, &frame).unwrap(), b"to b");

    // A moderator deafens b: no more frames, and the next epoch is closed to b (whose
    // client does not know it, so would play anything it could open).
    let acts = sa.on_host(updated(&b, |p| p.server_deaf = true), 400);
    assert!(!sa.sends_to(&b.session));
    assert!(keys_in(&acts).is_none(), "the only peer is deaf");
    let frame = sa.seal(b"not to b").unwrap();
    assert!(opens(&mut sb, &a, &frame).is_none());
    // Mute changes do not rekey.
    let acts = sa.on_host(updated(&b, |p| p.server_deaf = true), 500);
    assert!(
        !acts
            .iter()
            .any(|a| matches!(a, Act::Event(VoiceEvent::Rekeyed(_))))
    );
}

#[test]
fn deafening_drops_a_peer_from_the_pending_epoch_without_waiting_for_it() {
    let ((a, ka), (b, kb), (c, _)) = (who(1), who(2), who(3));
    let (mut sa, _) = join(&a, ka, &[], 0);
    let (mut sb, _) = join(&b, kb, &[&a], 10);
    sa.on_host(HostInput::Joined(participant(&b)), 10);
    let pending = sa.on_host(HostInput::Joined(participant(&c)), 20);
    assert!(keys_in(&pending).is_none(), "waits for the pending epoch");
    // b deafens before it said it has the pending epoch: that epoch seals for nobody, and
    // the next one goes to c alone.
    let acts = sa.on_host(updated(&b, |p| p.self_deaf = true), 1_030);
    assert!(!sa.sends_to(&b.session));
    let next = keys_in(&acts).expect("the next epoch, for c");
    assert_eq!(next.keys.iter().map(|k| k.to).collect::<Vec<_>>(), [c.id]);
    // A Keyed from b for an epoch it was not wrapped does not make it hear.
    let keyed = Signal::Keyed { epoch: next.epoch };
    sa.on_host(
        HostInput::Signal(VoiceSignal {
            from: b.id,
            voice_session: b.session,
            data: Opaque(sb.seal_signal(&a.session, &keyed).unwrap()),
        }),
        1_040,
    );
    assert!(!sa.sends_to(&b.session));
    sa.on_time(1_030 + ACTIVATE_WITHIN_MS);
    assert!(!sa.sends_to(&b.session) && sa.sends_to(&c.session));
}

#[test]
fn a_deaf_stay_installs_no_keys_and_a_bots_never_listens() {
    let ((a, ka), (b, kb)) = (who(1), who(2));
    let (mut sa, a_acts) = join(&a, ka, &[&b], 0);
    // a wrapped to b before it learned b is deaf; b's stay is a bot's that never listens.
    let mut participants = vec![participant(&a), participant(&b)];
    participants[1].self_deaf = true;
    let joined = Joined {
        channel_id: CH,
        voice_session: b.session,
        participants,
        ice_servers: Vec::new(),
        ice_policy: IcePolicy::Relay,
        mesh_max: 8,
        bitrate: 64_000,
    };
    let mut sb = Stay::new(b.id, &joined, kb, false, false, true);
    sb.begin(&joined, 0);
    let got = sb.on_host(deliver(keys_in(&a_acts).unwrap(), &a, &b), 10);
    assert!(got.is_empty(), "nothing installed, nothing said: {got:?}");
    // Told to listen, it does not; and what a seals stays closed to it.
    sb.set_self(None, Some(false));
    assert!(sb.deafened());
    sa.on_time(ACTIVATE_WITHIN_MS);
    let frame = sa.seal(b"music request").unwrap();
    assert!(
        sb.keys.open(&a.session, &frame).is_err(),
        "no key installed"
    );
}

#[test]
fn a_server_muted_or_speechless_peer_is_not_played() {
    let (a, b, mut sa, mut sb) = keyed_pair();
    let frame = sb.seal(b"one").unwrap();
    assert_eq!(opens(&mut sa, &b, &frame).unwrap(), b"one");
    sa.on_host(updated(&b, |p| p.server_mute = true), 30);
    assert!(!sa.plays(&b.session));
    assert!(opens(&mut sa, &b, &sb.seal(b"two").unwrap()).is_none());
    sa.on_host(updated(&b, |p| p.can_speak = false), 40);
    assert!(opens(&mut sa, &b, &sb.seal(b"three").unwrap()).is_none());
    sa.on_host(updated(&b, |_| {}), 50);
    assert_eq!(
        opens(&mut sa, &b, &sb.seal(b"four").unwrap()).unwrap(),
        b"four"
    );
    assert!(sa.plays(&b.session));
    let _ = a;
}

#[test]
fn a_changed_key_is_reported_with_its_member_and_nothing_else_names_one() {
    let member = MemberId::from_bytes([2; 16]);
    assert!(matches!(
        refusal(member, AddError::KeyChanged),
        VoiceEvent::KeyChanged { member: m } if m == member
    ));
    for e in [
        AddError::Missing,
        AddError::Refused(VoiceError::Replay),
        AddError::Unpinned("disk full".into()),
    ] {
        assert!(matches!(refusal(member, e), VoiceEvent::Warning(_)));
    }
}

mod recover;
