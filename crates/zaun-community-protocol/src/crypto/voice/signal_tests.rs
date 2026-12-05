//! Sealed signals: round trip, the wrong target, another sender, tampering, replays, sizes.

use super::*;
use crate::crypto::{SECRET_KEY_LEN, SecretKey};
use crate::ids::{ChannelId, CommunityId, MemberId};
use crate::keys::SIGNATURE_LEN;

const COMMUNITY: CommunityId = CommunityId::from_bytes([7; 32]);
const CHANNEL: ChannelId = ChannelId::from_bytes([9; 16]);

struct Member {
    id: MemberId,
    sk: SecretKey,
    keys: GroupKeys,
}

fn member(n: u8) -> Member {
    let id = MemberId::from_bytes([n; 16]);
    let sk = SecretKey::from_bytes(&[n; SECRET_KEY_LEN]);
    let keys = GroupKeys::new(&sk, COMMUNITY, CHANNEL, id, 1, 1_000).unwrap();
    Member { id, sk, keys }
}

/// `who` learns `of`'s key package from the roster.
fn learn(who: &mut Member, of: &Member) {
    who.keys
        .add_peer(of.id, &of.sk.public_key(), &of.keys.key_package().to_wire())
        .unwrap();
}

/// Every pair of `members` knows each other.
fn mesh(n: u8) -> Vec<Member> {
    let mut all: Vec<Member> = (1..=n).map(member).collect();
    for i in 0..all.len() {
        for j in 0..all.len() {
            if i != j {
                let (a, b) = if i < j {
                    let (l, r) = all.split_at_mut(j);
                    (&mut l[i], &r[0])
                } else {
                    let (l, r) = all.split_at_mut(i);
                    (&mut r[0], &l[j])
                };
                learn(a, b);
            }
        }
    }
    all
}

fn session_of(m: &Member) -> VoiceSessionId {
    m.keys.voice_session()
}

fn seal(from: &mut Member, to: &Member, payload: &[u8]) -> Vec<u8> {
    let to = session_of(to);
    from.keys.seal_signal(&from.sk, &to, payload).unwrap()
}

fn open(at: &mut Member, from: &Member, wire: &[u8]) -> Result<Vec<u8>, VoiceError> {
    let from = session_of(from);
    at.keys.open_signal(&from, wire).map(|p| p.to_vec())
}

const OFFER: &[u8] =
    br#"{"t":"offer","sdp":"v=0\r\na=candidate:1 1 udp 1 192.0.2.7 4242 typ host\r\n"}"#;

#[test]
fn a_signal_opens_only_at_its_target_and_hides_its_payload() {
    let mut m = mesh(3);
    let (a, rest) = m.split_first_mut().unwrap();
    let (b, c) = rest.split_first_mut().unwrap();
    let c = &mut c[0];
    let wire = seal(a, b, OFFER);
    assert_eq!(wire.len(), OFFER.len() + SIGNAL_OVERHEAD);
    // What the host relays shows nothing of the SDP or the address in it.
    assert!(!wire.windows(9).any(|w| w == b"192.0.2.7"));
    assert!(!wire.windows(5).any(|w| w == b"offer"));
    assert_eq!(open(b, a, &wire).unwrap(), OFFER);
    // c is a's peer too, but the signal names b: it does not verify for c.
    assert!(matches!(open(c, a, &wire), Err(VoiceError::Signed(_))));
}

#[test]
fn each_signal_takes_the_next_counter_and_a_replay_is_refused() {
    let mut m = mesh(2);
    let (a, b) = m.split_at_mut(1);
    let (a, b) = (&mut a[0], &mut b[0]);
    let first = seal(a, b, b"one");
    let second = seal(a, b, b"two");
    assert_eq!(first[2..10], 0u64.to_be_bytes());
    assert_eq!(second[2..10], 1u64.to_be_bytes());
    // Out of order within the window is fine; the same signal twice is not.
    assert_eq!(open(b, a, &second).unwrap(), b"two");
    assert_eq!(open(b, a, &first).unwrap(), b"one");
    assert_eq!(open(b, a, &first), Err(VoiceError::Replay));
    assert_eq!(open(b, a, &second), Err(VoiceError::Replay));
    // A signal that failed does not use up its counter.
    let third = seal(a, b, b"three");
    let mut broken = third.clone();
    let last = broken.len() - SIGNATURE_LEN - 1;
    broken[last] ^= 1;
    assert!(open(b, a, &broken).is_err());
    assert_eq!(open(b, a, &third).unwrap(), b"three");
    // Far behind the newest: refused.
    let mut late = Vec::new();
    for n in 0..=REPLAY_WINDOW {
        let wire = seal(a, b, format!("n{n}").as_bytes());
        if n == 0 {
            late = wire;
        } else {
            open(b, a, &wire).unwrap();
        }
    }
    assert_eq!(open(b, a, &late), Err(VoiceError::Replay));
}

#[test]
fn every_altered_byte_is_refused() {
    let mut m = mesh(2);
    let (a, b) = m.split_at_mut(1);
    let (a, b) = (&mut a[0], &mut b[0]);
    let wire = seal(a, b, OFFER);
    // format, suite, counter, enc, ciphertext and tag, signature: one byte of each.
    let ct = 10 + KEM_CIPHERTEXT_LEN;
    for at in [0, 1, 2, 9, 10, ct - 1, ct, wire.len() - SIGNATURE_LEN - 1] {
        let mut bad = wire.clone();
        bad[at] ^= 0x40;
        assert!(open(b, a, &bad).is_err(), "byte {at}");
    }
    for at in [wire.len() - SIGNATURE_LEN, wire.len() - 1] {
        let mut bad = wire.clone();
        bad[at] ^= 0x40;
        assert!(
            matches!(open(b, a, &bad), Err(VoiceError::Signed(_))),
            "byte {at}"
        );
    }
    // Cut or extended.
    assert!(open(b, a, &wire[..wire.len() - 1]).is_err());
    let mut longer = wire.clone();
    longer.push(0);
    assert!(open(b, a, &longer).is_err());
    assert_eq!(
        open(b, a, &wire[..SIGNAL_OVERHEAD]),
        Err(VoiceError::Length("signal"))
    );
    // Untouched, it still opens.
    assert_eq!(open(b, a, &wire).unwrap(), OFFER);
}

#[test]
fn another_member_cannot_claim_a_signal_nor_can_it_be_reflected() {
    let mut m = mesh(3);
    let (a, rest) = m.split_first_mut().unwrap();
    let (b, c) = rest.split_first_mut().unwrap();
    let c = &mut c[0];
    let wire = seal(a, b, OFFER);

    // c strips a's signature and signs the same sealed bytes as its own signal to b: the
    // signature verifies under c's key, but the payload was sealed for a's route.
    let body = &wire[..wire.len() - SIGNATURE_LEN];
    let mut message = signed_header(c, b, 0);
    message.extend_from_slice(&body[10..]);
    let sig = crate::crypto::sign(&c.sk, crate::crypto::Context::VoiceSignal, &message).unwrap();
    let mut claimed = body.to_vec();
    claimed.extend_from_slice(sig.as_bytes());
    assert_eq!(open(b, c, &claimed), Err(VoiceError::Signal));

    // The host hands a's signal back to a as if b sent it.
    assert!(matches!(open(a, b, &wire), Err(VoiceError::Signed(_))));
    // Or to b as if c sent it, untouched.
    assert!(matches!(open(b, c, &wire), Err(VoiceError::Signed(_))));
}

/// The signed header of `from`'s signals to `to`, rebuilt from the module table.
fn signed_header(from: &Member, to: &Member, counter: u64) -> Vec<u8> {
    let (f, t) = (from.keys.key_package(), to.keys.key_package());
    let mut h = vec![0x01, SUITE_V1];
    h.extend_from_slice(COMMUNITY.as_bytes());
    h.extend_from_slice(CHANNEL.as_bytes());
    h.extend_from_slice(from.id.as_bytes());
    h.extend_from_slice(f.package().voice_session.as_bytes());
    h.extend_from_slice(&f.hash());
    h.extend_from_slice(to.id.as_bytes());
    h.extend_from_slice(t.package().voice_session.as_bytes());
    h.extend_from_slice(&t.hash());
    h.extend_from_slice(&counter.to_be_bytes());
    assert_eq!(h.len(), SIGNAL_HEADER_LEN);
    h
}

#[test]
fn the_signature_covers_the_documented_header_and_the_sealed_bytes() {
    let mut m = mesh(2);
    let (a, b) = m.split_at_mut(1);
    let (a, b) = (&mut a[0], &mut b[0]);
    let wire = seal(a, b, b"hello");
    let (body, sig) = wire.split_at(wire.len() - SIGNATURE_LEN);
    let mut message = signed_header(a, b, 0);
    message.extend_from_slice(&body[10..]);
    let sig = crate::keys::Signature::from_bytes(sig).unwrap();
    assert_eq!(
        crate::crypto::verify(
            &a.sk.public_key(),
            &sig,
            crate::crypto::Context::VoiceSignal,
            &message,
            1
        ),
        Ok(())
    );
}

#[test]
fn sizes_are_bounded_and_a_deafened_peer_is_still_signalled() {
    let mut m = mesh(2);
    let (a, b) = m.split_at_mut(1);
    let (a, b) = (&mut a[0], &mut b[0]);
    assert_eq!(SIGNAL_OVERHEAD, 4_520);
    assert_eq!(SIGNAL_WIRE_MAX, 12_712);
    let to = session_of(b);
    // Deafened: no keys go to b, but its connection still needs signals.
    a.keys.set_listening(&to, false);
    let max = vec![b'x'; SIGNAL_PAYLOAD_MAX];
    let wire = a.keys.seal_signal(&a.sk, &to, &max).unwrap();
    assert_eq!(wire.len(), SIGNAL_WIRE_MAX);
    assert_eq!(open(b, a, &wire).unwrap(), max);
    let over = vec![b'x'; SIGNAL_PAYLOAD_MAX + 1];
    assert_eq!(
        a.keys.seal_signal(&a.sk, &to, &over),
        Err(VoiceError::Length("signal"))
    );
    assert_eq!(
        a.keys.seal_signal(&a.sk, &to, b""),
        Err(VoiceError::Length("signal"))
    );
    // Not a peer: nothing to seal to or open from.
    let stranger = VoiceSessionId::from_bytes([0xee; 16]);
    assert_eq!(
        a.keys.seal_signal(&a.sk, &stranger, b"x"),
        Err(VoiceError::UnknownPeer)
    );
    assert_eq!(
        a.keys.open_signal(&stranger, &wire).map(|p| p.to_vec()),
        Err(VoiceError::UnknownPeer)
    );
}

#[test]
fn routes_need_one_channel_and_two_stays() {
    let a = member(1);
    let other = GroupKeys::new(
        &a.sk,
        COMMUNITY,
        ChannelId::from_bytes([10; 16]),
        a.id,
        1,
        1_000,
    )
    .unwrap();
    let pa = a.keys.key_package();
    assert_eq!(
        SignalRoute::between(pa, other.key_package()).unwrap_err(),
        VoiceError::Mismatch("channel_id")
    );
    assert_eq!(
        SignalRoute::between(pa, pa).unwrap_err(),
        VoiceError::Mismatch("voice_session")
    );
    assert_eq!(format!("{:?}", SignalRoute::between(pa, pa).ok()), "None");
}
