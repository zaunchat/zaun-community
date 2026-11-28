//! [`Core`]: the engine contract the runtime drives, and its implementation by [`Engine`].

use zaun_community_engine::Engine;
use zaun_community_engine::transport::{Effects, Inbound};

/// The engine contract the host drives: [`Engine`] in production, a fake in tests.
pub trait Core {
    /// Processes one transport event.
    fn handle(&mut self, input: Inbound) -> Effects;
    /// Runs timers and drains the outbox.
    fn tick(&mut self) -> Effects;
    /// When `tick` should next run, in clock milliseconds.
    fn next_deadline_ms(&self) -> Option<u64>;
    /// Notes of internal failures since the last call, for the host's log (never sent to
    /// members, specification §11).
    fn take_diagnostics(&mut self) -> Vec<String> {
        Vec::new()
    }
}

impl Core for Engine {
    fn handle(&mut self, input: Inbound) -> Effects {
        Engine::handle(self, input)
    }

    fn tick(&mut self) -> Effects {
        Engine::tick(self)
    }

    fn next_deadline_ms(&self) -> Option<u64> {
        Engine::next_deadline_ms(self)
    }

    fn take_diagnostics(&mut self) -> Vec<String> {
        Engine::take_diagnostics(self)
    }
}
