//! Work for the engine thread that does not come from a connection: the operator's bot
//! commands (`zaun-host bot …`), the bot runtime's crash reports and its bots' log entries
//! (ADR-0019).

use crossbeam_channel::Sender;
use serde_json::Value;
use zaun_community_engine::repo::bot_logs::NewEntry;
use zaun_community_engine::{HostedBot, OperatorBotOp};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::ids::{BotId, CommunityId};

/// One job for the engine thread.
#[derive(Debug)]
pub enum AdminJob {
    /// The bot runtime attached to the local link: load the hosted bots.
    LoadHosted,
    /// A bot crashed too often: mark it so and tell the members.
    Crashed(BotId),
    /// Hosted bots' log entries, for `bot.logs` (specification §8.13).
    BotLogs(Vec<(BotId, NewEntry)>),
    /// An operator command on a community's bots.
    Operator {
        /// The community.
        community: CommunityId,
        /// What to do (boxed: the other jobs are small).
        op: Box<OperatorBotOp>,
        /// The answer.
        reply: Sender<Result<Value, ErrorBody>>,
    },
    /// Every hosted bot's owner card, with its community (registry update checks).
    HostedCards {
        /// The answer.
        reply: Sender<Vec<HostedBot>>,
    },
}

/// Admin jobs queued for the engine before senders wait.
pub const ADMIN_CAPACITY: usize = 64;
