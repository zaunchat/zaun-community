//! [`Core`]: the engine contract the runtime drives, and its implementation by [`Engine`].

use serde_json::Value;
use zaun_community_engine::bot_policy::BotLoad;
use zaun_community_engine::repo::bot_logs::NewEntry;
use zaun_community_engine::transport::{Effects, Inbound};
use zaun_community_engine::{Engine, HostedBot, OperatorBotOp};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::ids::{BotId, CommunityId};

/// The engine contract the host drives: [`Engine`] in production, a fake in tests.
pub trait Core {
    /// Processes one transport event.
    fn handle(&mut self, input: Inbound) -> Effects;
    /// Runs timers and drains the outbox.
    fn tick(&mut self) -> Effects;
    /// When `tick` should next run, in clock milliseconds.
    fn next_deadline_ms(&self) -> Option<u64>;
    /// The pushes held for busy connections, now: the host is stopping.
    fn flush_held(&mut self) -> Effects {
        Effects::default()
    }
    /// Notes of internal failures since the last call, for the host's log (never sent to
    /// members, specification §11).
    fn take_diagnostics(&mut self) -> Vec<String> {
        Vec::new()
    }
    /// The rate limiter's counts since the last call, for the host's log (no content).
    fn take_rate_report(&mut self) -> Option<String> {
        None
    }
    /// The transport's input queue is `permille` full: the engine sheds load past a point.
    fn set_backlog(&mut self, _permille: u32) {}
    /// The hosted bots to start with the host (ADR-0019).
    fn hosted_bots(&mut self) -> Vec<BotLoad> {
        Vec::new()
    }
    /// After a host upgrade, crashed hosted bots run again (ADR-0021); before
    /// [`Self::hosted_bots`], which loads them.
    fn revive_bots(&mut self) -> Effects {
        Effects::default()
    }
    /// A hosted bot crashed too often.
    fn bot_crashed(&mut self, _bot: BotId) -> Effects {
        Effects::default()
    }
    /// Every hosted bot's owner card, for registry update checks.
    fn hosted_cards(&self) -> Vec<HostedBot> {
        Vec::new()
    }
    /// Hosted bots' log entries, for `bot.logs`.
    fn bot_logs(&mut self, _lines: &[(BotId, NewEntry)]) {}
    /// An operator command on a community's bots.
    fn operator_bot(
        &mut self,
        _community: CommunityId,
        _op: OperatorBotOp,
    ) -> (Result<Value, ErrorBody>, Effects) {
        (
            Err(ErrorBody::unsupported_feature("bots")),
            Effects::default(),
        )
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

    fn flush_held(&mut self) -> Effects {
        Engine::flush_held(self)
    }

    fn take_diagnostics(&mut self) -> Vec<String> {
        Engine::take_diagnostics(self)
    }

    fn take_rate_report(&mut self) -> Option<String> {
        Engine::take_rate_report(self)
    }

    fn set_backlog(&mut self, permille: u32) {
        Engine::set_backlog(self, permille);
    }

    fn hosted_bots(&mut self) -> Vec<BotLoad> {
        Engine::hosted_bots(self)
    }

    fn revive_bots(&mut self) -> Effects {
        Engine::revive_bots(self)
    }

    fn bot_crashed(&mut self, bot: BotId) -> Effects {
        Engine::bot_crashed(self, bot)
    }

    fn hosted_cards(&self) -> Vec<HostedBot> {
        Engine::hosted_cards(self)
    }

    fn bot_logs(&mut self, lines: &[(BotId, NewEntry)]) {
        Engine::bot_logs(self, lines);
    }

    fn operator_bot(
        &mut self,
        community: CommunityId,
        op: OperatorBotOp,
    ) -> (Result<Value, ErrorBody>, Effects) {
        Engine::operator_bot(self, community, op)
    }
}
