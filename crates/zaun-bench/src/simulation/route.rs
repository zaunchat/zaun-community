//! Routing between the engine's transport log and the simulated sessions.

use std::collections::HashMap;

use zaun_community_engine::transport::{Inbound, TransportRef};
use zaun_community_protocol::client::Session;
use zaun_community_protocol::framing::{Inbound as Frame, classify};

use crate::simulation::harness::Sim;

impl Sim {
    /// Marks a node whose session has texts to send.
    pub fn mark(&mut self, i: usize) {
        if !self.nodes[i].dirty {
            self.nodes[i].dirty = true;
            self.dirty.push(i);
        }
    }

    /// Delivers engine output to online sessions and their replies to the engine until both
    /// sides are quiet. Texts for offline members are dropped (counted as undelivered).
    pub fn pump(&mut self) {
        loop {
            let now = self.now();
            for out in std::mem::take(&mut self.transport.sent) {
                if out.text.contains("\"RATE_LIMITED\"") {
                    self.meter.rate_limited += 1;
                }
                let Some(&i) = self.index.get(&out.to) else {
                    self.meter.undelivered += 1;
                    continue;
                };
                let node = &mut self.nodes[i];
                node.got.0 += 1;
                node.got.1 += out.text.len() as u64;
                let Some(session) = node.session.as_mut() else {
                    self.meter.undelivered += 1;
                    continue;
                };
                let events = session.receive(&out.text, now);
                node.observe(events, now);
                self.mark(i);
            }
            self.transport.controls.clear();
            if self.dirty.is_empty() {
                return;
            }
            for i in std::mem::take(&mut self.dirty) {
                self.nodes[i].dirty = false;
                let texts = self.nodes[i]
                    .session
                    .as_mut()
                    .map(Session::drain_transmit)
                    .unwrap_or_default();
                let tref = self.nodes[i].tref.clone();
                for text in &texts {
                    self.nodes[i].sent.0 += 1;
                    self.nodes[i].sent.1 += text.len() as u64;
                }
                for text in texts {
                    self.input(Inbound::Text(tref.clone(), text));
                }
            }
        }
    }
}

/// The label of a client text: its command type for a whole envelope and for the last
/// fragment of one (where the engine processes it), `fragment` for the others.
pub fn label(
    pending: &mut HashMap<TransportRef, &'static str>,
    tref: &TransportRef,
    text: &str,
    kind: &'static str,
) -> &'static str {
    let Frame::Fragment(f) = classify(text) else {
        return kind;
    };
    if f.index == 0 {
        pending.insert(tref.clone(), kind);
    }
    if f.index + 1 < f.count {
        return "fragment";
    }
    pending.remove(tref).unwrap_or("other")
}
