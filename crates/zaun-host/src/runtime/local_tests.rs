//! Local `bot:` connections: their input reaches the engine through the [`LocalLink`] and
//! their output comes back on it, never through the SimpleX port.

use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{bounded, unbounded};
use zaun_community_engine::clock::{Clock, ManualClock};
use zaun_community_engine::transport::{Control, Effects, Inbound, Outbound, TransportRef};

use super::fakes::{Call, FakeCore, FakePort};
use super::local::LocalRoute;
use super::{LocalOutbound, Pipeline, is_local};
use crate::log::{Level, Logger};
use crate::transport::TransportEvent;

const WAIT: Duration = Duration::from_secs(5);

fn r(id: &str) -> TransportRef {
    TransportRef(id.into())
}

#[test]
fn a_bot_connection_talks_to_the_engine_without_simplex() {
    let (seen_tx, seen) = unbounded();
    let (calls_tx, calls) = unbounded();
    let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(5_000));
    let core = FakeCore {
        seen: seen_tx,
        deadline: None,
    };
    let log = Logger::new(Level::Off);
    let mut pipeline = Pipeline::start_engine(move || Ok(core), clock, log).unwrap();
    let link = pipeline.local_link().unwrap();
    let (local_tx, local) = unbounded();
    link.attach(local_tx);
    let port = Arc::new(FakePort {
        calls: calls_tx,
        connections: 0,
        friends: Vec::new(),
        refuse_files: None,
    });
    let files = Arc::new(crate::files::Files::new(std::path::Path::new(
        "/nonexistent",
    )));
    // A SimpleX member alongside the bot: its reply still goes to the port.
    let (events_tx, events_rx) = bounded::<TransportEvent>(8);
    pipeline
        .attach(port, events_rx.into_iter(), files, 3, log)
        .unwrap();

    link.inbound().send(Inbound::Opened(r("bot:x"))).unwrap();
    link.inbound()
        .send(Inbound::Text(r("bot:x"), "hi".into()))
        .unwrap();
    assert_eq!(
        local.recv_timeout(WAIT).unwrap(),
        LocalOutbound::Text {
            to: r("bot:x"),
            text: "re:hi".into()
        }
    );
    link.inbound()
        .send(Inbound::Text(r("bot:x"), "bye".into()))
        .unwrap();
    assert!(matches!(
        local.recv_timeout(WAIT).unwrap(),
        LocalOutbound::Text { .. }
    ));
    assert_eq!(
        local.recv_timeout(WAIT).unwrap(),
        LocalOutbound::Control(Control::Close(r("bot:x")))
    );

    events_tx.send(TransportEvent::Opened(5, true)).unwrap();
    events_tx
        .send(TransportEvent::Frame(5, "m".into()))
        .unwrap();
    assert_eq!(
        calls.recv_timeout(WAIT).unwrap(),
        Call::Send(5, "re:m".into())
    );

    drop(events_tx);
    drop(link);
    pipeline.join_reader();
    pipeline.drain_engine();
    pipeline.stop_engine();
    let seen: Vec<Inbound> = seen.try_iter().collect();
    assert_eq!(seen[0], Inbound::Opened(r("bot:x")));
    assert_eq!(seen[1], Inbound::Text(r("bot:x"), "hi".into()));
    // The port never saw anything for the bot.
    assert!(calls.try_iter().all(|c| c == Call::Send(5, "re:m".into())));
    assert!(local.try_recv().is_err());
}

#[test]
fn local_items_split_out_in_order_and_drop_without_a_receiver() {
    let route = LocalRoute::default();
    let mut batch = Effects::default();
    for (to, text) in [("bot:a", "1"), ("7", "2"), ("bot:a", "3")] {
        batch.send.push(Outbound {
            to: r(to),
            text: text.into(),
        });
    }
    batch.control.push(Control::Close(r("bot:a")));
    batch.control.push(Control::Close(r("7")));
    assert_eq!(route.take_local(&mut batch.clone()), 3, "nobody registered");

    let link = super::LocalLink::new(unbounded().0, Arc::new(route));
    let (tx, rx) = unbounded();
    link.attach(tx);
    // The route inside the link is the one that now has a receiver.
    let route = &link.route_for_tests();
    assert_eq!(route.take_local(&mut batch), 0);
    assert_eq!(batch.send.len(), 1);
    assert_eq!(batch.control, [Control::Close(r("7"))]);
    let got: Vec<LocalOutbound> = rx.try_iter().collect();
    assert_eq!(got.len(), 3);
    assert!(matches!(&got[0], LocalOutbound::Text { text, .. } if text == "1"));
    assert!(matches!(&got[1], LocalOutbound::Text { text, .. } if text == "3"));
    link.detach();
    assert!(is_local(&r("bot:")) && !is_local(&r("12")) && !is_local(&r("botx")));
}
