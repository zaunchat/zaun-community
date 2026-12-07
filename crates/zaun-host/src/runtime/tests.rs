//! The adapter and its threads, with a fake engine, a fake port and a scripted event source.

use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Receiver, unbounded};
use zaun_community_engine::clock::{Clock, ManualClock};
use zaun_community_engine::transport::{Inbound, TransportRef};

use super::Pipeline;
use super::fakes::{Call, FakeCore, FakePort};
use crate::log::{Level, Logger};
use crate::transport::TransportEvent;

struct Run {
    pipeline: Pipeline,
    calls: Receiver<Call>,
    seen: Receiver<Inbound>,
}

fn run(
    events: impl Iterator<Item = TransportEvent> + Send + 'static,
    connections: usize,
    deadline: Option<u64>,
) -> Run {
    run_with(events, connections, deadline, Vec::new())
}

fn run_with(
    events: impl Iterator<Item = TransportEvent> + Send + 'static,
    connections: usize,
    deadline: Option<u64>,
    friends: Vec<(i64, bool)>,
) -> Run {
    let (seen_tx, seen) = unbounded();
    let (calls_tx, calls) = unbounded();
    let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(5_000));
    let core = FakeCore {
        seen: seen_tx,
        deadline,
    };
    let log = Logger::new(Level::Off);
    let mut pipeline = Pipeline::start_engine(move || Ok(core), clock, log).unwrap();
    let port = Arc::new(FakePort {
        calls: calls_tx,
        connections,
        friends,
        refuse_files: None,
    });
    let files = Arc::new(crate::files::Files::new(std::path::Path::new(
        "/nonexistent",
    )));
    pipeline.attach(port, events, files, 3, log).unwrap();
    Run {
        pipeline,
        calls,
        seen,
    }
}

/// Runs a finite script to completion: the reader ends, the engine and sender drain.
fn finish(mut r: Run) -> (Vec<Call>, Vec<Inbound>) {
    r.pipeline.join_reader();
    r.pipeline.drain_engine();
    r.pipeline.stop_engine();
    (r.calls.try_iter().collect(), r.seen.try_iter().collect())
}

fn r(id: &str) -> TransportRef {
    TransportRef(id.into())
}

#[test]
fn events_map_onto_the_engine_and_effects_onto_the_port() {
    use TransportEvent as E;
    let script = vec![
        E::Request(1),
        E::Opened(5, true),
        E::Frame(5, "hello".into()),
        E::Ignored,
        E::Offline(true),
        E::Failed("Send: SX-CHT-006".into()),
        E::Frame(5, "bye".into()),
        E::Closed(5),
    ];
    let (calls, seen) = finish(run(script.into_iter(), 0, None));
    assert_eq!(
        seen,
        vec![
            Inbound::Opened(r("5")),
            Inbound::Text(r("5"), "hello".into()),
            Inbound::Text(r("5"), "bye".into()),
            Inbound::Closed(r("5")),
        ]
    );
    let expected = vec![
        Call::Accept(1),
        Call::Send(5, "re:hello".into()),
        Call::Send(5, "re:bye".into()),
        Call::Remove(5),
    ];
    assert_eq!(calls, expected, "texts first, then the close, in order");
}

#[test]
fn friends_from_before_a_restart_are_re_announced_before_any_event() {
    let script = vec![
        TransportEvent::Frame(4, "hi".into()),
        TransportEvent::Opened(9, true),
    ];
    let friends = vec![(4, true), (6, true)];
    let (_, seen) = finish(run_with(script.into_iter(), 0, None, friends));
    let opened = |id: &str| Inbound::Opened(r(id));
    let text = Inbound::Text(r("4"), "hi".into());
    assert_eq!(seen, vec![opened("4"), opened("6"), text, opened("9")]);
}

#[test]
fn only_post_quantum_connections_reach_the_engine() {
    use TransportEvent as E;
    let script = vec![
        // A classical connection: closed, its frames dropped, its removal not passed on.
        E::Opened(5, false),
        E::Frame(5, "x".into()),
        E::Closed(5),
        // A frame from a connection never announced.
        E::Frame(8, "who".into()),
    ];
    let friends = vec![(7, true)];
    let (calls, seen) = finish(run_with(script.into_iter(), 0, None, friends));
    assert_eq!(seen, vec![Inbound::Opened(r("7"))]);
    let removed: Vec<_> = calls
        .iter()
        .filter(|c| matches!(c, Call::Remove(_)))
        .collect();
    assert_eq!(removed, [&Call::Remove(5)]);
}

#[test]
fn a_connection_that_loses_post_quantum_has_a_grace_then_is_closed() {
    use super::transport_loops::PQ_GRACE_FRAMES;
    use TransportEvent as E;
    let mut script = vec![
        E::Opened(6, true),
        E::Frame(6, "hi".into()),
        // A ratchet re-sync: post-quantum is off until each side got a message, then on again.
        E::Changed(6, false),
        E::Frame(6, "during".into()),
        E::Changed(6, true),
        E::Frame(6, "after".into()),
        // Off for good: its grace runs out, and it is closed.
        E::Changed(6, false),
    ];
    let grace = usize::try_from(PQ_GRACE_FRAMES).unwrap();
    script.extend((0..=grace).map(|i| E::Frame(6, format!("f{i}"))));
    script.push(E::Frame(6, "late".into()));
    let (calls, seen) = finish(run_with(script.into_iter(), 0, None, Vec::new()));
    let texts: Vec<_> = seen
        .iter()
        .filter_map(|i| match i {
            Inbound::Text(_, t) => Some(t.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        &texts[..3],
        ["hi", "during", "after"],
        "kept through the re-sync"
    );
    assert_eq!(texts.len(), 3 + grace, "{texts:?}");
    assert_eq!(seen.last(), Some(&Inbound::Closed(r("6"))));
    assert!(calls.contains(&Call::Remove(6)));
}

#[test]
fn a_connection_re_announced_mid_re_sync_gets_the_grace() {
    use TransportEvent as E;
    let script = vec![
        E::Frame(4, "hi".into()),
        E::Changed(4, true),
        E::Frame(4, "ok".into()),
    ];
    let (calls, seen) = finish(run_with(script.into_iter(), 0, None, vec![(4, false)]));
    assert_eq!(
        seen,
        vec![
            Inbound::Opened(r("4")),
            Inbound::Text(r("4"), "hi".into()),
            Inbound::Text(r("4"), "ok".into()),
        ]
    );
    assert!(
        !calls.iter().any(|c| matches!(c, Call::Remove(_))),
        "{calls:?}"
    );
}

#[test]
fn requests_over_the_connection_cap_are_rejected() {
    let script = vec![TransportEvent::Request(8), TransportEvent::Request(9)];
    let (calls, _) = finish(run(script.into_iter(), 3, None));
    assert_eq!(calls, vec![Call::Reject(8), Call::Reject(9)]);
    let (calls, _) = finish(run(vec![TransportEvent::Request(8)].into_iter(), 2, None));
    assert_eq!(calls, vec![Call::Accept(8)]);
}

#[test]
fn texts_to_foreign_refs_are_dropped_and_exit_stops_the_reader() {
    use TransportEvent as E;
    let script = vec![
        E::Opened(4, true),
        E::Frame(4, "bad".into()),
        E::Exited,
        E::Opened(6, true),
    ];
    let (calls, seen) = finish(run(script.into_iter(), 0, None));
    assert!(calls.is_empty(), "{calls:?}");
    let opened = Inbound::Opened(r("4"));
    assert_eq!(seen, vec![opened, Inbound::Text(r("4"), "bad".into())]);
}

#[test]
fn the_engine_ticks_at_its_deadline_without_input() {
    let (events_tx, events_rx) = unbounded::<TransportEvent>();
    let mut run = run(events_rx.into_iter(), 0, Some(5_000));
    let call = run.calls.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(call, Call::Send(7, "tick".into()));
    // A clean stop while the reader is still blocked on the client's events.
    run.pipeline.stop_engine();
    drop(events_tx);
    run.pipeline.join_reader();
    assert!(run.seen.try_iter().next().is_none());
}

#[test]
fn a_core_that_fails_to_open_fails_the_start() {
    let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(0));
    let failed = Pipeline::start_engine(
        || Err::<FakeCore, _>(crate::HostError::Invalid("no")),
        clock,
        Logger::new(Level::Off),
    );
    assert!(matches!(failed, Err(crate::HostError::Invalid("no"))));
}
