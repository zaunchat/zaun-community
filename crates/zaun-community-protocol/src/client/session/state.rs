//! [`SessionState`] and the session's timing constants (§10.5).

use crate::client::WelcomeError;

/// Where the session is in its lifecycle (§6.1, §6.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionState {
    /// No `session.hello` sent yet.
    Idle,
    /// `session.hello` sent; commands wait for the welcome.
    AwaitingWelcome,
    /// The welcome verified; commands flow.
    Ready,
    /// The welcome failed verification; nothing more may be sent on this session.
    Failed(WelcomeError),
}

/// How long a due `sync.ack` waits for a command to go with (§10.5). A SimpleX connection
/// sends one message at a time, so a command sent right after a lone ack would wait a relay
/// round trip behind it; the cadence (16 frames or 15 s) has room for this. It is the §5.4
/// packing hold, which no frame may exceed.
pub const ACK_LINGER_MS: u64 = 100;

/// A session that sent nothing for this long sends a `sync.ack` with its cursors (§10.5): the
/// host pushes only to members that sent a command or ack within the last 5 minutes.
pub const KEEP_ALIVE_MS: u64 = 4 * 60_000;

/// A session that sent nothing for longer than this was inactive at the host, which left
/// out pushes meanwhile: it sends `sync.resume`, ahead of its next command when one goes at
/// the same moment (§10.5).
pub const RESUME_AFTER_SILENCE_MS: u64 = 5 * 60_000;
