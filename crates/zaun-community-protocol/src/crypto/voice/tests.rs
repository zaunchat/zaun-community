//! Behaviour tests of the voice layer: round trips, tampering, wrong keys, replays, rekeys.

use std::collections::HashMap;

use super::sframe::{ReplayWindow, session_tag};
use super::*;
use crate::crypto::{SECRET_KEY_LEN, SecretKey};
use crate::ids::{ChannelId, CommunityId, MemberId};
use crate::keys::SIGNATURE_LEN;

const COMMUNITY: CommunityId = CommunityId::from_bytes([7; 32]);
const CHANNEL: ChannelId = ChannelId::from_bytes([9; 16]);
const OTHER_CHANNEL: ChannelId = ChannelId::from_bytes([10; 16]);

struct Member {
    id: MemberId,
    sk: SecretKey,
}

impl Member {
    fn new(n: u8) -> Self {
        Self {
            id: MemberId::from_bytes([n; 16]),
            sk: SecretKey::from_bytes(&[n; SECRET_KEY_LEN]),
        }
    }

    fn keys(&self) -> GroupKeys {
        GroupKeys::new(&self.sk, COMMUNITY, CHANNEL, self.id, 1, 1_000).unwrap()
    }

    fn package(&self, identity: &VoiceIdentity, session: VoiceSessionId) -> SignedKeyPackage {
        KeyPackage::create(
            &self.sk, identity, COMMUNITY, CHANNEL, self.id, session, 1_000,
        )
        .unwrap()
    }

    fn expect(&self) -> PackageExpectation {
        PackageExpectation {
            community_id: COMMUNITY,
            channel_id: CHANNEL,
            member_id: self.id,
            min_suite: 1,
        }
    }
}

fn session(n: u8) -> VoiceSessionId {
    VoiceSessionId::from_bytes([n; 16])
}

fn ctx(sender: &Member, sender_session: VoiceSessionId, epoch: u32) -> WrapContext {
    WrapContext {
        community_id: COMMUNITY,
        channel_id: CHANNEL,
        sender_member: sender.id,
        sender_session,
        epoch,
    }
}

/// Both sides learn each other's key packages.
fn meet(a: &mut GroupKeys, am: &Member, b: &mut GroupKeys, bm: &Member) {
    a.add_peer(bm.id, &bm.sk.public_key(), &b.key_package().to_wire())
        .unwrap();
    b.add_peer(am.id, &am.sk.public_key(), &a.key_package().to_wire())
        .unwrap();
}

/// `sender` rekeys and every listed peer installs its share; then the sender activates.
fn rekey_to(sender: &mut GroupKeys, sm: &Member, peers: &mut [&mut GroupKeys]) -> u32 {
    let rekey = sender.rekey(&sm.sk, 2_000).unwrap();
    for peer in peers.iter_mut() {
        let t = rekey
            .targets
            .iter()
            .find(|t| t.voice_session == peer.voice_session())
            .unwrap();
        peer.accept_sender_keys(
            &sender.voice_session(),
            &rekey.sender_keys,
            t.wrapped.as_bytes(),
        )
        .unwrap();
    }
    assert!(sender.activate());
    rekey.epoch
}

#[test]
fn key_package_round_trips_at_its_fixed_size() {
    let a = Member::new(1);
    let id = VoiceIdentity::generate().unwrap();
    let p = a.package(&id, session(1));
    let wire = p.to_wire();
    assert_eq!(wire.len(), KEY_PACKAGE_WIRE_LEN);
    assert_eq!(KEY_PACKAGE_WIRE_LEN, 1_306 + SIGNATURE_LEN);
    let back = KeyPackage::verify(&wire, &a.sk.public_key(), &a.expect()).unwrap();
    assert_eq!(back, p);
    assert_eq!(back.package().kem_public, *id.public_key());
    assert_eq!(back.package().voice_session, session(1));
    assert_eq!(back.hash(), p.hash());
}

#[test]
fn key_package_rejects_other_keys_fields_and_tampering() {
    let (a, b) = (Member::new(1), Member::new(2));
    let id = VoiceIdentity::generate().unwrap();
    let wire = a.package(&id, session(1)).to_wire();

    // Signed by A but checked under B's key (what a host substituting A's key would need).
    let under_b = PackageExpectation {
        member_id: a.id,
        ..b.expect()
    };
    assert!(matches!(
        KeyPackage::verify(&wire, &b.sk.public_key(), &under_b),
        Err(VoiceError::Signed(_))
    ));
    // A forged package: B signs a package that names A.
    let forged =
        KeyPackage::create(&b.sk, &id, COMMUNITY, CHANNEL, a.id, session(1), 1_000).unwrap();
    assert!(matches!(
        KeyPackage::verify(&forged.to_wire(), &a.sk.public_key(), &a.expect()),
        Err(VoiceError::Signed(_))
    ));
    // Right signer, wrong expectations.
    let mut e = a.expect();
    e.channel_id = OTHER_CHANNEL;
    assert_eq!(
        KeyPackage::verify(&wire, &a.sk.public_key(), &e),
        Err(VoiceError::Mismatch("channel_id"))
    );
    let mut e = a.expect();
    e.member_id = b.id;
    assert_eq!(
        KeyPackage::verify(&wire, &a.sk.public_key(), &e),
        Err(VoiceError::Mismatch("member_id"))
    );
    let mut e = a.expect();
    e.community_id = CommunityId::from_bytes([8; 32]);
    assert_eq!(
        KeyPackage::verify(&wire, &a.sk.public_key(), &e),
        Err(VoiceError::Mismatch("community_id"))
    );
    // Any flipped byte, in the body or the signature, fails.
    for i in [0, 1, 40, 100, 900, 1_305, 1_306, KEY_PACKAGE_WIRE_LEN - 1] {
        let mut bad = wire.clone();
        bad[i] ^= 1;
        assert!(
            KeyPackage::verify(&bad, &a.sk.public_key(), &a.expect()).is_err(),
            "byte {i}"
        );
    }
    assert_eq!(
        KeyPackage::verify(&wire[1..], &a.sk.public_key(), &a.expect()),
        Err(VoiceError::Length("key package"))
    );
}

#[test]
fn a_wrapped_key_opens_only_for_its_recipient_context_and_bytes() {
    let (a, b, c) = (Member::new(1), Member::new(2), Member::new(3));
    let (bid, cid) = (
        VoiceIdentity::generate().unwrap(),
        VoiceIdentity::generate().unwrap(),
    );
    let (bp, cp) = (b.package(&bid, session(2)), c.package(&cid, session(3)));
    let key = SenderKey::from_bytes(&[0x42; 32]);
    let cx = ctx(&a, session(1), 5);
    let w = key.wrap_for(&cx, &bp).unwrap();
    assert_eq!(w.as_bytes().len(), WRAPPED_KEY_LEN);
    assert_eq!(WRAPPED_KEY_LEN, 1_168);

    let opened = SenderKey::unwrap(&bid, &cx, &bp, &w).unwrap();
    assert_eq!(opened.expose(), key.expose());
    // Two wraps of the same key differ (fresh encapsulation each time).
    assert_ne!(key.wrap_for(&cx, &bp).unwrap(), w);

    // Another recipient's identity and package.
    assert_eq!(
        SenderKey::unwrap(&cid, &cx, &cp, &w).unwrap_err(),
        VoiceError::Unwrap
    );
    // The right package with the wrong identity.
    assert_eq!(
        SenderKey::unwrap(&cid, &cx, &bp, &w).unwrap_err(),
        VoiceError::Mismatch("kem_public")
    );
    // Wrong epoch, sender session, sender member or channel in the context.
    for other in [
        ctx(&a, session(1), 6),
        ctx(&a, session(9), 5),
        ctx(&c, session(1), 5),
        WrapContext {
            channel_id: OTHER_CHANNEL,
            ..cx
        },
    ] {
        assert_eq!(
            SenderKey::unwrap(&bid, &other, &bp, &w).unwrap_err(),
            VoiceError::Unwrap
        );
    }
    // A package re-signed for the same identity but another session: the AAD differs.
    let bp2 = b.package(&bid, session(2));
    assert_eq!(bp2.package().kem_public, bp.package().kem_public);
    let bp_other = b.package(&bid, session(4));
    assert!(SenderKey::unwrap(&bid, &cx, &bp_other, &w).is_err());
    // Tampering anywhere in enc or the ciphertext.
    for i in [0, 600, 1_119, 1_120, 1_150, 1_167] {
        let mut bad = *w.as_bytes();
        bad[i] ^= 0x80;
        let bad = WrappedKey::from_bytes(&bad).unwrap();
        assert_eq!(
            SenderKey::unwrap(&bid, &cx, &bp, &bad).unwrap_err(),
            VoiceError::Unwrap,
            "byte {i}"
        );
    }
    // Wrapping to a package from another channel is refused.
    let foreign =
        KeyPackage::create(&b.sk, &bid, COMMUNITY, OTHER_CHANNEL, b.id, session(2), 1).unwrap();
    assert_eq!(
        key.wrap_for(&cx, &foreign).unwrap_err(),
        VoiceError::Mismatch("channel_id")
    );
    assert_eq!(
        WrappedKey::from_bytes(&[0; 10]).unwrap_err(),
        VoiceError::Length("wrapped key")
    );
}

#[test]
fn sender_keys_are_bound_to_the_sender_and_each_wrapped_key() {
    let (a, b, c) = (Member::new(1), Member::new(2), Member::new(3));
    let bid = VoiceIdentity::generate().unwrap();
    let bp = b.package(&bid, session(2));
    let cid = VoiceIdentity::generate().unwrap();
    let cp = c.package(&cid, session(3));
    let cx = ctx(&a, session(1), 0);
    let key = SenderKey::generate().unwrap();
    let w = key.wrap_for(&cx, &bp).unwrap();
    let entry = RecipientEntry {
        member_id: b.id,
        voice_session: session(2),
        wrapped_hash: w.hash(),
    };
    let signed = SenderKeys::sign_epoch(&a.sk, &cx, vec![entry], 3_000).unwrap();
    let wire = signed.to_wire().unwrap();
    let expect = SenderKeysExpectation {
        community_id: COMMUNITY,
        channel_id: CHANNEL,
        sender_member: a.id,
        min_suite: 1,
    };
    let back = SenderKeys::verify(&wire, &a.sk.public_key(), &expect).unwrap();
    assert_eq!(back, signed);
    assert_eq!(back.keys().kid, kid_for(&session(1), 0));
    assert_eq!(back.entry_for(&bp, &w).unwrap(), &entry);

    // A wrapped key the sender did not sign for B (the host wrapping a key of its own).
    let rogue = SenderKey::generate().unwrap().wrap_for(&cx, &bp).unwrap();
    assert_eq!(
        back.entry_for(&bp, &rogue).unwrap_err(),
        VoiceError::WrappedHash
    );
    // C is not a recipient.
    assert_eq!(
        back.entry_for(&cp, &w).unwrap_err(),
        VoiceError::NotARecipient
    );
    // Under another member's key, or with any byte flipped.
    assert!(matches!(
        SenderKeys::verify(&wire, &c.sk.public_key(), &expect),
        Err(VoiceError::Signed(_))
    ));
    for i in [4, 20, 60, 100, wire.len() - 1] {
        let mut bad = wire.clone();
        bad[i] ^= 1;
        assert!(
            SenderKeys::verify(&bad, &a.sk.public_key(), &expect).is_err(),
            "byte {i}"
        );
    }
    let wrong_sender = SenderKeysExpectation {
        sender_member: c.id,
        ..expect.clone()
    };
    assert_eq!(
        SenderKeys::verify(&wire, &a.sk.public_key(), &wrong_sender).unwrap_err(),
        VoiceError::Mismatch("sender_member")
    );
    // Repeated and excess recipients are refused when signing.
    assert_eq!(
        SenderKeys::sign_epoch(&a.sk, &cx, vec![entry, entry], 1).unwrap_err(),
        VoiceError::Recipients
    );
}

#[test]
fn sender_keys_sizes_match_the_published_limits() {
    let a = Member::new(1);
    let cx = ctx(&a, session(1), 7);
    let entries: Vec<_> = (0..MAX_RECIPIENTS)
        .map(|i| {
            #[allow(clippy::cast_possible_truncation, reason = "i < 31")]
            let n = i as u8 + 10;
            RecipientEntry {
                member_id: MemberId::from_bytes([n; 16]),
                voice_session: session(n),
                wrapped_hash: [n; 32],
            }
        })
        .collect();
    let full = SenderKeys::sign_epoch(&a.sk, &cx, entries.clone(), 1).unwrap();
    assert_eq!(full.to_wire().unwrap().len(), SENDER_KEYS_WIRE_MAX);
    assert_eq!(SENDER_KEYS_WIRE_MAX, 5_468);
    let one = SenderKeys::sign_epoch(&a.sk, &cx, entries[..1].to_vec(), 1).unwrap();
    assert_eq!(
        one.to_wire().unwrap().len(),
        4 + SENDER_KEYS_FIXED_LEN + RECIPIENT_ENTRY_LEN + SIGNATURE_LEN
    );
    let mut too_many = entries;
    too_many.push(RecipientEntry {
        member_id: MemberId::from_bytes([200; 16]),
        voice_session: session(200),
        wrapped_hash: [0; 32],
    });
    assert_eq!(
        SenderKeys::sign_epoch(&a.sk, &cx, too_many, 1).unwrap_err(),
        VoiceError::Recipients
    );
}

#[test]
fn frames_round_trip_and_reject_tampering_metadata_and_replays() {
    let key = SenderKey::generate().unwrap();
    let kid = kid_for(&session(1), 3);
    let mut sealer = FrameSealer::new(&key, kid);
    let mut opener = FrameOpener::new(&key, kid);
    let f0 = sealer.seal(b"meta", b"opus frame 0").unwrap();
    let f1 = sealer.seal(b"meta", b"opus frame 1").unwrap();
    assert!(f0.len() <= b"opus frame 0".len() + SFRAME_OVERHEAD_MAX);
    // Out of order within the window is fine; each counter once.
    assert_eq!(opener.open(b"meta", &f1).unwrap(), b"opus frame 1");
    assert_eq!(opener.open(b"meta", &f0).unwrap(), b"opus frame 0");
    assert_eq!(opener.open(b"meta", &f0), Err(VoiceError::Replay));
    assert_eq!(opener.open(b"meta", &f1), Err(VoiceError::Replay));

    let f2 = sealer.seal(b"meta", b"two").unwrap();
    // Wrong metadata, flipped ciphertext or tag: no plaintext, and the counter stays unused.
    assert_eq!(opener.open(b"other", &f2), Err(VoiceError::Open));
    let mut bad = f2.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert_eq!(opener.open(b"meta", &bad), Err(VoiceError::Open));
    let mut bad = f2.clone();
    let (_, hlen) = Header::parse(&f2).unwrap();
    bad[hlen] ^= 1;
    assert_eq!(opener.open(b"meta", &bad), Err(VoiceError::Open));
    assert_eq!(opener.open(b"meta", &f2).unwrap(), b"two");

    // A header edited to another counter does not authenticate.
    let f3 = sealer.seal(b"", b"three").unwrap();
    let (h, len) = Header::parse(&f3).unwrap();
    let mut moved = Header {
        kid: h.kid,
        ctr: 99,
    }
    .to_bytes();
    moved.extend_from_slice(&f3[len..]);
    assert_eq!(opener.open(b"", &moved), Err(VoiceError::Open));
    // A header edited to another KID is not this opener's.
    let mut other = Header {
        kid: kid_for(&session(1), 4),
        ctr: h.ctr,
    }
    .to_bytes();
    other.extend_from_slice(&f3[len..]);
    assert_eq!(opener.open(b"", &other), Err(VoiceError::UnknownKid));
    // The same KID and frame under another base key does not open.
    let mut stranger = FrameOpener::new(&SenderKey::generate().unwrap(), kid);
    assert_eq!(stranger.open(b"", &f3), Err(VoiceError::Open));
    assert_eq!(opener.open(b"", &f3).unwrap(), b"three");
}

#[test]
fn the_frame_replay_window_drops_frames_older_than_1024_counters() {
    let key = SenderKey::generate().unwrap();
    let kid = kid_for(&session(1), 0);
    let mut sealer = FrameSealer::new(&key, kid);
    let mut opener = FrameOpener::new(&key, kid);
    let frames: Vec<_> = (0..3000).map(|_| sealer.seal(b"", b"x").unwrap()).collect();
    opener.open(b"", &frames[1500]).unwrap();
    // A video frame that waited for its packets while 1 000 later seals went by still opens.
    opener.open(b"", &frames[500]).unwrap();
    assert_eq!(opener.open(b"", &frames[476]), Err(VoiceError::Replay));
    opener.open(b"", &frames[477]).unwrap();
    opener.open(b"", &frames[1499]).unwrap();
    opener.open(b"", &frames[2999]).unwrap();
    assert_eq!(opener.open(b"", &frames[1500]), Err(VoiceError::Replay));
    assert_eq!(opener.open(b"", &frames[1975]), Err(VoiceError::Replay));
    opener.open(b"", &frames[1976]).unwrap();
    // Around the ring: what was seen a full turn ago is not taken for this counter.
    opener.open(b"", &frames[2998]).unwrap();
    assert_eq!(opener.open(b"", &frames[2998]), Err(VoiceError::Replay));
}

#[test]
fn the_replay_window_forgets_what_it_moves_past_and_only_that() {
    let mut w = ReplayWindow::default();
    for c in [5, 7, 9] {
        w.check(c).unwrap();
        w.mark(c);
    }
    // 133 moves the window to 6..=133: 7 and 9 are still remembered, 5 is out of it.
    w.mark(133);
    assert_eq!(w.check(7), Err(VoiceError::Replay));
    assert_eq!(w.check(5), Err(VoiceError::Replay));
    w.check(8).unwrap();
    // A counter in the slot 7 had (7 + 128) is new, though the slot held 7.
    w.mark(134);
    w.check(135).unwrap();
    w.mark(135);
    assert_eq!(w.check(135), Err(VoiceError::Replay));
    assert_eq!(w.check(7), Err(VoiceError::Replay), "out of the window now");
    w.mark(10_000);
    w.check(9_990).unwrap();
    assert_eq!(w.check(9_872), Err(VoiceError::Replay));
}

#[test]
fn a_three_way_call_rekeys_so_a_leaver_cannot_read_and_a_joiner_cannot_read_back() {
    let (am, bm, cm, dm) = (
        Member::new(1),
        Member::new(2),
        Member::new(3),
        Member::new(4),
    );
    let (mut a, mut b, mut c) = (am.keys(), bm.keys(), cm.keys());
    meet(&mut a, &am, &mut b, &bm);
    meet(&mut a, &am, &mut c, &cm);
    meet(&mut b, &bm, &mut c, &cm);
    assert_eq!(a.seal(b"", b"too early"), Err(VoiceError::NoSenderKey));
    assert_eq!(rekey_to(&mut a, &am, &mut [&mut b, &mut c]), 0);
    assert_eq!(rekey_to(&mut b, &bm, &mut [&mut a, &mut c]), 0);

    let hello = a.seal(b"", b"hello").unwrap();
    assert_eq!(
        b.open(b"", &hello).unwrap(),
        (a.voice_session(), b"hello".to_vec())
    );
    assert_eq!(
        c.open(b"", &hello).unwrap(),
        (a.voice_session(), b"hello".to_vec())
    );
    let from_b = b.seal(b"", b"hi").unwrap();
    assert_eq!(
        a.open_from(&b.voice_session(), b"", &from_b).unwrap(),
        b"hi"
    );
    // The transport says A sent it, but it carries B's KID.
    assert_eq!(
        c.open_from(&a.voice_session(), b"", &from_b),
        Err(VoiceError::UnknownKid)
    );

    // C leaves: A and B forget C, A rekeys to B only.
    assert!(a.remove_peer(&c.voice_session()));
    assert!(b.remove_peer(&c.voice_session()));
    assert!(a.needs_rekey());
    let before = a.seal(b"", b"still epoch 0").unwrap();
    assert_eq!(c.open(b"", &before).unwrap().1, b"still epoch 0");
    assert_eq!(rekey_to(&mut a, &am, &mut [&mut b]), 1);
    let secret = a.seal(b"", b"after C left").unwrap();
    assert_eq!(b.open(b"", &secret).unwrap().1, b"after C left");
    assert_eq!(c.open(b"", &secret), Err(VoiceError::UnknownKid));
    // B still opens an epoch-0 frame that was in flight (the previous epoch is kept), once.
    assert_eq!(b.open(b"", &before).unwrap().1, b"still epoch 0");
    assert_eq!(b.open(b"", &before), Err(VoiceError::Replay));

    // D joins: gets epoch 2 only, so it cannot read frames from before it joined.
    let mut d = dm.keys();
    meet(&mut a, &am, &mut d, &dm);
    meet(&mut b, &bm, &mut d, &dm);
    assert_eq!(rekey_to(&mut a, &am, &mut [&mut b, &mut d]), 2);
    let now = a.seal(b"", b"welcome D").unwrap();
    assert_eq!(d.open(b"", &now).unwrap().1, b"welcome D");
    assert_eq!(b.open(b"", &now).unwrap().1, b"welcome D");
    assert_eq!(d.open(b"", &secret), Err(VoiceError::UnknownKid));
    assert_eq!(d.open(b"", &hello), Err(VoiceError::UnknownKid));
}

#[test]
fn a_peer_that_does_not_listen_is_wrapped_nothing_until_it_listens_again() {
    let (am, bm, cm) = (Member::new(1), Member::new(2), Member::new(3));
    let (mut a, mut b, mut c) = (am.keys(), bm.keys(), cm.keys());
    meet(&mut a, &am, &mut b, &bm);
    meet(&mut a, &am, &mut c, &cm);
    meet(&mut b, &bm, &mut c, &cm);
    // C is deafened (a hosted bot always is): A's epochs are neither wrapped to C nor name it.
    assert!(a.set_listening(&c.voice_session(), false));
    assert!(!a.set_listening(&c.voice_session(), false), "no change");
    let rekey = a.rekey(&am.sk, 2_000).unwrap();
    assert_eq!(rekey.targets.len(), 1);
    assert_eq!(rekey.targets[0].voice_session, b.voice_session());
    let expected = SenderKeysExpectation {
        community_id: COMMUNITY,
        channel_id: CHANNEL,
        sender_member: am.id,
        min_suite: 1,
    };
    let signed = SenderKeys::verify(&rekey.sender_keys, &am.sk.public_key(), &expected).unwrap();
    let named: Vec<VoiceSessionId> = signed
        .keys()
        .recipients
        .iter()
        .map(|r| r.voice_session)
        .collect();
    assert_eq!(named, vec![b.voice_session()]);
    b.accept_sender_keys(
        &a.voice_session(),
        &rekey.sender_keys,
        rekey.targets[0].wrapped.as_bytes(),
    )
    .unwrap();
    assert!(a.activate());
    let frame = a.seal(b"", b"not for C").unwrap();
    assert_eq!(b.open(b"", &frame).unwrap().1, b"not for C");
    assert_eq!(c.open(b"", &frame), Err(VoiceError::UnknownKid));
    // C still speaks: its epochs reach A and B, and they open its frames.
    assert_eq!(rekey_to(&mut c, &cm, &mut [&mut a, &mut b]), 0);
    let from_c = c.seal(b"", b"music").unwrap();
    assert_eq!(a.open(b"", &from_c).unwrap().1, b"music");

    // C listens again: the next epoch is due, and wrapped to it.
    assert!(!a.needs_rekey());
    assert!(a.set_listening(&c.voice_session(), true));
    assert!(a.needs_rekey());
    assert_eq!(rekey_to(&mut a, &am, &mut [&mut b, &mut c]), 1);
    let frame = a.seal(b"", b"for C too").unwrap();
    assert_eq!(c.open(b"", &frame).unwrap().1, b"for C too");
    // An unknown session changes nothing.
    assert!(!a.set_listening(&session(99), false));
}

#[test]
fn old_or_misdirected_sender_keys_are_refused() {
    let (am, bm, cm) = (Member::new(1), Member::new(2), Member::new(3));
    let (mut a, mut b, mut c) = (am.keys(), bm.keys(), cm.keys());
    meet(&mut a, &am, &mut b, &bm);
    meet(&mut a, &am, &mut c, &cm);
    let r0 = a.rekey(&am.sk, 1).unwrap();
    let r1 = a.rekey(&am.sk, 2).unwrap();
    let share = |r: &Rekey, s: VoiceSessionId| {
        r.targets
            .iter()
            .find(|t| t.voice_session == s)
            .unwrap()
            .wrapped
            .clone()
    };
    let from = a.voice_session();
    assert_eq!(
        b.accept_sender_keys(
            &from,
            &r1.sender_keys,
            share(&r1, b.voice_session()).as_bytes()
        )
        .unwrap(),
        1
    );
    // Epoch 0 arriving after epoch 1 (a host replaying an old message).
    assert_eq!(
        b.accept_sender_keys(
            &from,
            &r0.sender_keys,
            share(&r0, b.voice_session()).as_bytes()
        ),
        Err(VoiceError::StaleEpoch)
    );
    // C's share handed to B.
    assert_eq!(
        b.accept_sender_keys(
            &from,
            &r1.sender_keys,
            share(&r1, c.voice_session()).as_bytes()
        ),
        Err(VoiceError::WrappedHash)
    );
    // Attributed to the wrong sender session, or to a stranger.
    assert_eq!(
        c.accept_sender_keys(&c.voice_session(), &r1.sender_keys, &[0; WRAPPED_KEY_LEN]),
        Err(VoiceError::UnknownPeer)
    );
    // A peer that left.
    assert!(c.remove_peer(&from));
    assert_eq!(
        c.accept_sender_keys(
            &from,
            &r1.sender_keys,
            share(&r1, c.voice_session()).as_bytes()
        ),
        Err(VoiceError::UnknownPeer)
    );
}

#[test]
fn a_host_cannot_substitute_a_peers_key_package() {
    let (am, bm, host) = (Member::new(1), Member::new(2), Member::new(66));
    let mut a = am.keys();
    let b = bm.keys();
    // The host makes its own package naming B, signed with its own key.
    let rogue = VoiceIdentity::generate().unwrap();
    let fake = KeyPackage::create(
        &host.sk,
        &rogue,
        COMMUNITY,
        CHANNEL,
        bm.id,
        b.voice_session(),
        1,
    )
    .unwrap();
    assert!(matches!(
        a.add_peer(bm.id, &bm.sk.public_key(), &fake.to_wire()),
        Err(VoiceError::Signed(_))
    ));
    // B's real package, claimed for another member.
    assert!(
        a.add_peer(host.id, &bm.sk.public_key(), &b.key_package().to_wire())
            .is_err()
    );
    // Re-adding the same package is harmless; a different one under the same session is not.
    a.add_peer(bm.id, &bm.sk.public_key(), &b.key_package().to_wire())
        .unwrap();
    a.add_peer(bm.id, &bm.sk.public_key(), &b.key_package().to_wire())
        .unwrap();
    let other = bm.package(&VoiceIdentity::generate().unwrap(), b.voice_session());
    assert_eq!(
        a.add_peer(bm.id, &bm.sk.public_key(), &other.to_wire()),
        Err(VoiceError::Mismatch("voice_session"))
    );
}

#[test]
fn colliding_kid_tags_are_refused() {
    // Find two sessions whose 24-bit KID tags collide (a birthday search, ~4 000 tries).
    let mut seen: HashMap<u64, VoiceSessionId> = HashMap::new();
    let (s1, s2) = (0u64..)
        .find_map(|i| {
            let mut b = [0u8; 16];
            b[..8].copy_from_slice(&i.to_be_bytes());
            let s = VoiceSessionId::from_bytes(b);
            seen.insert(session_tag(&s), s).map(|prev| (prev, s))
        })
        .unwrap();
    assert_ne!(s1, s2);
    // Same tag, same epoch: the same KID, which is why the second one is refused.
    assert_eq!(kid_for(&s1, 0), kid_for(&s2, 0));

    let (am, bm, cm) = (Member::new(1), Member::new(2), Member::new(3));
    let mut a = am.keys();
    let pb = bm.package(&VoiceIdentity::generate().unwrap(), s1);
    let pc = cm.package(&VoiceIdentity::generate().unwrap(), s2);
    a.add_peer(bm.id, &bm.sk.public_key(), &pb.to_wire())
        .unwrap();
    assert_eq!(
        a.add_peer(cm.id, &cm.sk.public_key(), &pc.to_wire()),
        Err(VoiceError::KidCollision)
    );
}

#[test]
fn secrets_never_appear_in_debug_output() {
    let key = SenderKey::from_bytes(&[0xab; 32]);
    assert_eq!(format!("{key:?}"), "SenderKey(<redacted>)");
    let seed = [0x5a; 32];
    let id = VoiceIdentity::from_seed(&seed).unwrap();
    let text = format!("{id:?}");
    assert!(!text.contains("5a5a"), "{text}");
    assert!(!text.contains(&crate::b64::encode(&seed)), "{text}");
    let am = Member::new(1);
    let g = am.keys();
    let text = format!("{g:?}");
    assert!(text.starts_with("GroupKeys"), "{text}");
    let sealer = FrameSealer::new(&key, 1);
    assert!(!format!("{sealer:?}").contains("ab"));
}

#[test]
fn voice_session_ids_are_base64url_in_json() {
    let s = session(1);
    let json = serde_json::to_string(&s).unwrap();
    assert_eq!(json, format!("\"{}\"", s.to_b64()));
    assert_eq!(serde_json::from_str::<VoiceSessionId>(&json).unwrap(), s);
    assert!(serde_json::from_str::<VoiceSessionId>("\"AAAA\"").is_err());
    assert_ne!(
        VoiceSessionId::random().unwrap(),
        VoiceSessionId::random().unwrap()
    );
}
