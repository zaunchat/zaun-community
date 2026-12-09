//! What a connection can make the host do before it binds (specification §5.2, §5.3, §6.2,
//! §12): a resent hello reuses its signed proof; an unbound connection keeps one small
//! reassembly, and all of them share a byte budget; every fragment and every non-envelope
//! text costs a `commands` token before any work.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Net, code};
use zaun_community_engine::conn::{ConnState, ConnTable, UNBOUND_BUFFERED, unbound_reassembler};
use zaun_community_engine::transport::{Inbound, TransportRef};
use zaun_community_protocol::framing::{FragId, Fragment, Pushed, encode};
use zaun_community_protocol::ids::{Nonce, RequestId};

fn hello_text(c: &support::Client, rid: RequestId, nonce: Nonce) -> String {
    let body = json!({"versions": {"min": 1, "max": 1}, "client_nonce": nonce,
        "capabilities": ["frag"], "community_id": null});
    c.envelope("session.hello", rid, None, None, &body)
}

fn responses(net: &mut Net, c: &mut support::Client) -> Vec<Value> {
    c.pull(net);
    std::mem::take(&mut c.responses)
}

#[test]
fn a_resent_hello_gets_the_same_proof() {
    let mut net = Net::new();
    let mut c = net.connect("hello");
    let (rid, nonce) = (RequestId::random().unwrap(), Nonce::random().unwrap());
    let text = hello_text(&c, rid, nonce);
    c.send_text(&mut net, &text);
    let first = c.take_response(rid).unwrap();
    // Past the quiet time of §7.3, so the resend is answered again.
    net.advance(31_000);
    c.send_text(&mut net, &text);
    let second = c.take_response(rid).unwrap();
    assert_eq!(
        first["body"]["host_challenge"],
        second["body"]["host_challenge"]
    );
    assert_eq!(first["body"]["proof"], second["body"]["proof"]);
}

/// Sends `json` in fragments of `chunk` bytes with frame id `id`, `skip_last` leaving the
/// reassembly open.
fn send_fragments(
    net: &mut Net,
    tref: &TransportRef,
    json: &str,
    chunk: usize,
    id: u8,
    skip_last: bool,
) {
    let parts: Vec<&str> = json
        .as_bytes()
        .chunks(chunk)
        .map(|b| std::str::from_utf8(b).unwrap())
        .collect();
    let frag = FragId::from_bytes([id; 8]);
    let n = parts.len() - usize::from(skip_last);
    for (i, part) in parts.iter().enumerate().take(n) {
        let text = format!("zaun:1f:{}:{i}:{}:{part}", frag.to_b64(), parts.len());
        net.feed(Inbound::Text(tref.clone(), text));
    }
}

#[test]
fn an_unbound_connection_reassembles_one_small_envelope() {
    // Nobody but the operator creates communities here.
    let mut net = Net::with_config(zaun_community_engine::EngineConfig::default());
    let mut c = net.connect("frag");
    // 40 KiB of envelope: over the unbound cap of a host where nobody else creates.
    let rid = RequestId::random().unwrap();
    let pad = "p".repeat(40 * 1024);
    let big = c.envelope("community.rotations", rid, None, None, &json!({"pad": pad}));
    send_fragments(&mut net, &c.tref.clone(), &big, 8_000, 1, false);
    let r = responses(&mut net, &mut c);
    assert!(r.is_empty(), "too large: discarded {r:?}");

    // Two interleaved reassemblies: the second start discards the first.
    let (r1, r2) = (RequestId::random().unwrap(), RequestId::random().unwrap());
    let a = hello_text(&c, r1, Nonce::random().unwrap());
    let b = hello_text(&c, r2, Nonce::random().unwrap());
    let tref = c.tref.clone();
    send_fragments(&mut net, &tref, &a, 40, 2, true);
    send_fragments(&mut net, &tref, &b, 40, 3, false);
    let last = a.as_bytes().chunks(40).count() - 1;
    let chunk = std::str::from_utf8(a.as_bytes().chunks(40).last().unwrap()).unwrap();
    let text = format!(
        "zaun:1f:{}:{last}:{}:{chunk}",
        FragId::from_bytes([2; 8]).to_b64(),
        last + 1
    );
    net.feed(Inbound::Text(tref, text));
    let got = responses(&mut net, &mut c);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0]["request_id"], json!(r2));
}

#[test]
fn every_fragment_costs_a_command_token() {
    let mut net = Net::new();
    let mut c = net.connect("charged");
    net.engine.set_rate_limit("connection.commands", 4, 60_000);
    let rid = RequestId::random().unwrap();
    let text = hello_text(&c, rid, Nonce::random().unwrap());
    // Five fragments: the fifth is refused before it is stored, and the hello never completes.
    let chunk = text.len().div_ceil(5);
    send_fragments(&mut net, &c.tref.clone(), &text, chunk, 4, false);
    assert!(responses(&mut net, &mut c).is_empty());
}

#[test]
fn non_protocol_text_costs_a_command_token_before_any_answer() {
    let mut net = Net::new();
    let mut c = net.connect("chatty");
    net.engine.set_rate_limit("connection.commands", 2, 60_000);
    for _ in 0..2 {
        net.feed(Inbound::Text(c.tref.clone(), "hello there".into()));
    }
    c.pull(&mut net);
    assert_eq!(c.notices.len(), 1);
    let r = c.call_with(
        &mut net,
        "session.hello",
        RequestId::random().unwrap(),
        None,
        None,
        &json!({"versions": {"min": 1, "max": 1}, "client_nonce": Nonce::random().unwrap(),
            "capabilities": [], "community_id": null}),
    );
    assert_eq!(code(&r), "RATE_LIMITED");
    assert_eq!(r["error"]["category"], "commands");
    // Unknown prefixes and malformed JSON are charged too, and once refused, not answered.
    net.feed(Inbound::Text(c.tref.clone(), "zaun:9:{}".into()));
    net.feed(Inbound::Text(c.tref.clone(), "zaun:1:{not json".into()));
    assert!(responses(&mut net, &mut c).is_empty());
}

#[test]
fn unbound_fragments_share_a_host_budget_and_the_oldest_goes() {
    let mut table = ConnTable::default();
    let chunk = "c".repeat(16 * 1024);
    let n = UNBOUND_BUFFERED / (32 * 1024) + 4;
    for i in 0..n {
        let tref = TransportRef(format!("u{i}"));
        let mut state = ConnState::new(i as i64, tref.clone(), 48);
        state.reassembler = unbound_reassembler(false);
        table.insert(state);
        for index in 0..2 {
            let f = Fragment {
                frag_id: FragId::from_bytes([1; 8]),
                index,
                count: 3,
                chunk: &chunk,
            };
            assert_eq!(
                table.push_fragment(&tref, f, i as u64),
                Some(Pushed::Pending)
            );
        }
    }
    assert!(table.unbound_fragment_bytes() <= UNBOUND_BUFFERED);
    let first = table.get(&TransportRef("u0".into())).unwrap();
    assert_eq!(
        first.reassembler.open_count(),
        0,
        "the oldest was discarded"
    );
    let last = table.get(&TransportRef(format!("u{}", n - 1))).unwrap();
    assert_eq!(last.reassembler.open_count(), 1);
    // Removing a connection gives its bytes back.
    let before = table.unbound_fragment_bytes();
    table.remove(&TransportRef(format!("u{}", n - 1)));
    assert_eq!(table.unbound_fragment_bytes(), before - 32 * 1024);
}

#[test]
fn a_whole_frame_still_reaches_the_host() {
    let mut net = Net::new();
    let mut c = net.connect("whole");
    let rid = RequestId::random().unwrap();
    let text = hello_text(&c, rid, Nonce::random().unwrap());
    for m in encode(&text, net.config.text_budget, FragId::random().unwrap())
        .unwrap()
        .into_messages()
    {
        net.feed(Inbound::Text(c.tref.clone(), m));
    }
    c.pull(&mut net);
    assert!(c.take_response(rid).is_some());
}
