//! Latency samples and traffic counters.

use std::collections::BTreeMap;

/// Durations of one kind of engine call, with the traffic they emitted.
#[derive(Debug, Clone, Default)]
pub struct Samples {
    ns: Vec<u64>,
    /// Transport messages emitted by these calls.
    pub msgs: u64,
    /// Bytes (UTF-8 text) emitted by these calls.
    pub bytes: u64,
}

impl Samples {
    /// Records one call.
    pub fn add(&mut self, ns: u64, msgs: u64, bytes: u64) {
        self.ns.push(ns);
        self.msgs += msgs;
        self.bytes += bytes;
    }

    /// Number of calls.
    #[must_use]
    pub fn count(&self) -> u64 {
        self.ns.len() as u64
    }

    /// Total time, ns.
    #[must_use]
    pub fn total_ns(&self) -> u64 {
        self.ns.iter().sum()
    }

    /// The `q`-quantile (0–1) by nearest rank, ns.
    #[must_use]
    pub fn quantile(&self, q: f64) -> u64 {
        if self.ns.is_empty() {
            return 0;
        }
        let mut v = self.ns.clone();
        v.sort_unstable();
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        let rank = ((q * v.len() as f64).ceil() as usize).clamp(1, v.len());
        v[rank - 1]
    }
}

/// Running totals over every engine call.
#[derive(Debug, Clone, Copy, Default)]
pub struct Totals {
    /// Engine calls.
    pub calls: u64,
    /// Time in the engine, ns.
    pub ns: u64,
    /// Transport messages emitted.
    pub msgs: u64,
    /// Bytes emitted.
    pub bytes: u64,
}

impl Totals {
    /// `self - earlier`.
    #[must_use]
    pub const fn since(self, earlier: Self) -> Self {
        Self {
            calls: self.calls - earlier.calls,
            ns: self.ns - earlier.ns,
            msgs: self.msgs - earlier.msgs,
            bytes: self.bytes - earlier.bytes,
        }
    }
}

/// Everything measured during one phase.
#[derive(Debug, Clone, Default)]
pub struct Meter {
    /// Totals of `handle` and `tick` together.
    pub total: Totals,
    /// `Engine::handle` calls by command type (`open`, `close`, `other` for the rest).
    pub handle: BTreeMap<&'static str, Samples>,
    /// `Engine::tick` calls.
    pub tick: Samples,
    /// Texts the simulated clients sent to the host.
    pub inbound_msgs: u64,
    /// Bytes the simulated clients sent to the host.
    pub inbound_bytes: u64,
    /// Engine texts addressed to members that were offline (dropped by the simulation).
    pub undelivered: u64,
    /// Engine texts carrying a `RATE_LIMITED` error (a refused `sync.ack` is re-sent later).
    pub rate_limited: u64,
}

impl Meter {
    /// Records one engine call in the totals.
    pub fn count(&mut self, ns: u64, msgs: u64, bytes: u64) {
        self.total.calls += 1;
        self.total.ns += ns;
        self.total.msgs += msgs;
        self.total.bytes += bytes;
    }

    /// The samples of one command type (empty when none).
    #[must_use]
    pub fn of(&self, kind: &str) -> Samples {
        self.handle.get(kind).cloned().unwrap_or_default()
    }
}

/// Which command a client text carries, by a cheap search of the envelope's `type`.
#[must_use]
pub fn kind_of(text: &str) -> &'static str {
    const KINDS: &[(&str, &str)] = &[
        ("\"type\":\"message.send\"", "message.send"),
        ("\"type\":\"sync.ack\"", "sync.ack"),
        ("\"type\":\"sync.resume\"", "sync.resume"),
        ("\"type\":\"sync.events\"", "sync.events"),
        ("\"type\":\"message.history\"", "message.history"),
        ("\"type\":\"message.search\"", "message.search"),
        ("\"type\":\"session.hello\"", "session.hello"),
        ("\"type\":\"invite.redeem\"", "invite.redeem"),
        ("\"type\":\"invite.create\"", "invite.create"),
        ("\"type\":\"community.create\"", "community.create"),
        ("\"type\":\"reaction.add\"", "reaction.add"),
        ("\"type\":\"message.edit\"", "message.edit"),
        ("\"type\":\"message.delete\"", "message.delete"),
        ("\"type\":\"signal.typing\"", "signal.typing"),
    ];
    KINDS
        .iter()
        .find(|(pattern, _)| text.contains(pattern))
        .map_or("other", |(_, kind)| kind)
}
