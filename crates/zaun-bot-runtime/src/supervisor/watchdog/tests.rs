//! The auto-defer clock starts when an interaction reaches the runtime, not when its handler
//! starts (specification §8.14).

use crate::prelude::*;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::Sender;

use super::guard::AUTO_DEFER;
use super::*;
use crate::state::Guards;

/// Records the commands it is sent and accepts them all.
#[derive(Default)]
struct Recorder(Mutex<Vec<(String, Value)>>);

impl HostLink for Recorder {
    fn command(&self, kind: &str, _: Option<&str>, body: String) -> Result<String, String> {
        let body = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        self.0
            .lock()
            .map_err(|e| e.to_string())?
            .push((kind.to_owned(), body));
        Ok("{}".to_owned())
    }

    fn upload(&self, _: &str, _: &str, _: &str, _: Vec<u8>) -> Result<String, String> {
        Err("no".to_owned())
    }
}

fn interaction(id: &str, kind: u8) -> Value {
    json!({ "interaction_id": id, "type": kind })
}

/// Runs the watchdog on its own thread until the returned sender says stop.
fn watch(guards: &Guards, link: &Arc<Recorder>) -> (Sender<Watch>, std::thread::JoinHandle<()>) {
    let (tx, rx) = crossbeam_channel::bounded(8);
    let (reports, _) = crossbeam_channel::bounded(8);
    let (guards, link) = (Arc::clone(guards), Arc::clone(link));
    let thread = std::thread::spawn(move || {
        let w = Watchdog {
            guards: &guards,
            link: link.as_ref(),
            reports: &reports,
            bot_id: "bot",
        };
        run(&rx, &w);
    });
    (tx, thread)
}

fn sent(link: &Recorder) -> Vec<(String, Value)> {
    link.0.lock().unwrap().clone()
}

#[test]
fn an_interaction_queued_behind_a_slow_call_is_deferred_from_its_arrival() {
    let guards = Guards::default();
    let link = Arc::new(Recorder::default());
    // Both arrived 2.5 s ago; the bot's thread has not started either handler.
    let then = crate::clock::now()
        .checked_sub(AUTO_DEFER)
        .expect("a monotonic clock past 2.5 s");
    assert_eq!(
        arrive(&guards, &interaction("cmd", 2), then).as_deref(),
        Some("cmd")
    );
    arrive(&guards, &interaction("click", 3), then);
    assert_eq!(arrive(&guards, &interaction("ac", 4), then), None);
    let (tx, thread) = watch(&guards, &link);
    tx.send(Watch::Wake).unwrap();
    for _ in 0..200 {
        if sent(&link).len() == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    tx.send(Watch::Stop).unwrap();
    thread.join().unwrap();
    let mut calls = sent(&link);
    calls.sort_by(|a, b| {
        a.1["interaction_id"]
            .as_str()
            .cmp(&b.1["interaction_id"].as_str())
    });
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(calls[0].1, json!({"interaction_id": "click", "type": 6}));
    assert_eq!(
        calls[1].1,
        json!({"interaction_id": "cmd", "type": 5, "data": {"flags": 64}})
    );
    // The handlers, when they run, find their interactions deferred.
    let all = guards.map.lock().unwrap();
    assert!(all["cmd"].deferred && all["click"].deferred);
}

#[test]
fn an_arrival_never_waits_for_an_answer_on_its_way() {
    let guards = Guards::default();
    // The bot is inside a call to the engine with its answer (as `respond` holds it).
    let _answering = guards.answering.lock().unwrap();
    let (tx, rx) = crossbeam_channel::bounded(1);
    let g = Arc::clone(&guards);
    std::thread::spawn(move || {
        let id = arrive(&g, &interaction("next", 2), crate::clock::now());
        let _ = tx.send(id);
    });
    let got = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("not blocked");
    assert_eq!(got.as_deref(), Some("next"));
}

#[test]
fn an_answered_or_young_interaction_is_left_alone() {
    let guards = Guards::default();
    let link = Arc::new(Recorder::default());
    let now = crate::clock::now();
    arrive(&guards, &interaction("young", 2), now);
    let then = now
        .checked_sub(AUTO_DEFER)
        .expect("a monotonic clock past 2.5 s");
    arrive(&guards, &interaction("answered", 2), then);
    guards
        .map
        .lock()
        .unwrap()
        .get_mut("answered")
        .unwrap()
        .responded = true;
    let (tx, thread) = watch(&guards, &link);
    tx.send(Watch::Wake).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    tx.send(Watch::Stop).unwrap();
    thread.join().unwrap();
    assert!(sent(&link).is_empty());
    // Done with it: its entry goes.
    done(&guards, "young");
    assert!(!guards.map.lock().unwrap().contains_key("young"));
}
