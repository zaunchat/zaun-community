//! A lost `voice.keys` is asked for again and answered, within bounds; key changes within a
//! second are coalesced (specification §8.12).

use super::*;

/// `w` asks for keys, as the host relays it.
fn request(w: &Who) -> VoiceKeysRequest {
    VoiceKeysRequest {
        from: w.id,
        voice_session: w.session,
    }
}

/// The members asked for their keys.
fn requested(acts: &[Act]) -> Vec<MemberId> {
    acts.iter()
        .filter_map(|a| match a {
            Act::RequestKeys(m) => Some(*m),
            _ => None,
        })
        .collect()
}

fn sent(acts: &[Act]) -> usize {
    acts.iter().filter(|a| matches!(a, Act::Keys(_))).count()
}

#[test]
fn a_lost_voice_keys_is_recovered_through_a_request() {
    let ((a, ka), (b, kb)) = (who(1), who(2));
    // a joins with b there; its epoch for b is lost on the way.
    let (mut sa, a_acts) = join(&a, ka, &[&b], 0);
    let (mut sb, _) = join(&b, kb, &[], 0);
    sb.on_host(HostInput::Joined(participant(&a)), 0);
    sb.on_time(ACTIVATE_WITHIN_MS);
    let lost = keys_in(&a_acts).unwrap().clone();
    // b never says it has it, so it seals after the wait, and b cannot open a's frames.
    sa.on_time(ACTIVATE_WITHIN_MS);
    assert!(sa.sends_to(&b.session));
    let t0 = 5_000;
    let frame = sa.seal(b"lost").unwrap();
    assert!(sb.open(&a.session, &frame, t0).is_none());

    // b asks only after two seconds without a key, then at most once per five seconds.
    assert_eq!(sb.next_deadline(), Some(t0 + KEY_MISSING_MS));
    assert!(requested(&sb.on_time(t0 + KEY_MISSING_MS - 1)).is_empty());
    assert_eq!(requested(&sb.on_time(t0 + KEY_MISSING_MS)), vec![a.id]);
    assert!(requested(&sb.on_time(t0 + KEY_MISSING_MS + 1_000)).is_empty());
    let again = t0 + KEY_MISSING_MS + REQUEST_EVERY_MS;
    assert_eq!(sb.next_deadline(), Some(again));

    // a sends its sealing epoch again, b's entry alone, as it first sent it.
    let answer = sa.on_host(HostInput::KeysRequest(request(&b)), 7_100);
    let body = keys_in(&answer).expect("an answer");
    assert_eq!(body, &lost);
    let got = sb.on_host(deliver(body, &a, &b), 7_200);
    assert!(!warned(&got), "{got:?}");
    let frame = sa.seal(b"found").unwrap();
    assert_eq!(sb.open(&a.session, &frame, 7_300).unwrap().1, b"found");
    assert_eq!(sb.next_deadline(), None, "nothing is missing any more");
    // The original, arriving late after all, is dropped without a word.
    let late = sb.on_host(deliver(&lost, &a, &b), 7_400);
    assert!(!warned(&late), "{late:?}");
}

#[test]
fn requests_are_answered_twice_per_epoch_and_only_to_a_listening_recipient() {
    let ((a, ka), (b, kb), (c, _)) = (who(1), who(2), who(3));
    let (mut sa, first) = join(&a, ka, &[&b], 0);
    let (mut sb, _) = join(&b, kb, &[&a], 0);
    let got = sb.on_host(deliver(keys_in(&first).unwrap(), &a, &b), 10);
    sa.on_host(told(&mut sb, &got, &b, &a), 20);
    let ask = |w: &Who| HostInput::KeysRequest(request(w));
    assert_eq!(sent(&sa.on_host(ask(&b), 100)), 1);
    assert_eq!(sent(&sa.on_host(ask(&b), 200)), 1);
    assert_eq!(sent(&sa.on_host(ask(&b), 300)), 0, "two answers per epoch");

    // A member that is not a peer, or one naming another's stay, gets nothing.
    assert_eq!(sent(&sa.on_host(ask(&c), 400)), 0);
    let mut forged = request(&b);
    forged.from = c.id;
    assert_eq!(sent(&sa.on_host(HostInput::KeysRequest(forged), 400)), 0);

    // c joins after the sealing epoch was made: it was not wrapped to c, so nothing is
    // resent; the next epoch is on its way to it.
    sa.on_host(HostInput::Joined(participant(&c)), 1_500);
    assert_eq!(sent(&sa.on_host(ask(&c), 1_600)), 0);

    // A deafened peer is resent nothing.
    let (_, b, mut sa, _) = keyed_pair();
    sa.on_host(updated(&b, |p| p.self_deaf = true), 50);
    assert_eq!(sent(&sa.on_host(ask(&b), 100)), 0);
}

#[test]
fn a_deaf_stay_never_asks_for_keys() {
    let ((a, ka), (b, kb)) = (who(1), who(2));
    let (mut sa, _) = join(&a, ka, &[&b], 0);
    let mut participants = vec![participant(&a), participant(&b)];
    participants[1].self_deaf = true;
    let joined = Joined {
        channel_id: CH,
        voice_session: b.session,
        participants,
        ice_servers: Vec::new(),
        ice_policy: IcePolicy::Relay,
        mesh_max: 8,
    };
    let mut sb = Stay::new(b.id, &joined, kb, false, true, false);
    sb.begin(&joined, 0);
    sa.on_time(ACTIVATE_WITHIN_MS);
    let frame = sa.seal(b"unheard").unwrap();
    assert!(sb.open(&a.session, &frame, 5_000).is_none());
    assert!(requested(&sb.on_time(60_000)).is_empty());
    assert_eq!(sb.next_deadline(), None);
}

#[test]
fn key_changes_within_a_second_go_into_one_epoch() {
    let ((a, ka), (b, kb), (c, _), (d, _)) = (who(1), who(2), who(3), who(4));
    let (mut sa, first) = join(&a, ka, &[&b], 0);
    let (mut sb, _) = join(&b, kb, &[&a], 0);
    let got = sb.on_host(deliver(keys_in(&first).unwrap(), &a, &b), 10);
    sa.on_host(told(&mut sb, &got, &b, &a), 20);

    // c and d join within the second after a's first epoch: nothing is sent until it is over,
    // and then one epoch goes to everyone.
    assert_eq!(
        sent(&sa.on_host(HostInput::Joined(participant(&c)), 300)),
        0
    );
    assert_eq!(
        sent(&sa.on_host(HostInput::Joined(participant(&d)), 600)),
        0
    );
    assert_eq!(sa.next_deadline(), Some(COALESCE_MS));
    assert_eq!(sent(&sa.on_time(COALESCE_MS - 1)), 0);
    let acts = sa.on_time(COALESCE_MS);
    assert_eq!(sent(&acts), 1);
    let to: BTreeSet<MemberId> = keys_in(&acts).unwrap().keys.iter().map(|k| k.to).collect();
    assert_eq!(to, [b.id, c.id, d.id].into_iter().collect());

    // d leaves at once: it hears nothing more, and the epoch without it is forced over the
    // pending one when the second is over.
    let left_acts = sa.on_host(left(&d), COALESCE_MS + 100);
    assert_eq!(sent(&left_acts), 0);
    assert!(!sa.sends_to(&d.session));
    assert_eq!(sa.next_deadline(), Some(2 * COALESCE_MS));
    let acts = sa.on_time(2 * COALESCE_MS);
    let to: BTreeSet<MemberId> = keys_in(&acts).unwrap().keys.iter().map(|k| k.to).collect();
    assert_eq!(to, [b.id, c.id].into_iter().collect());
}
