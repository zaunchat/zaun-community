//! Client defaults: the text budget, the batch type and the offered capabilities.

/// Default per-message text budget (§5.1): 13 124, the largest frame text one SimpleX
/// message carries uncompressed to a post-quantum connection with `simplex-client`'s limits.
/// This crate does not depend on `simplex-client`; `zaun-host` checks at compile time that
/// this equals the budget it derives from `simplex_client::limits`.
pub const DEFAULT_TEXT_BUDGET: usize = 13_124;

/// `type` of the coalesced event batch envelope (§10.5).
pub const EVENTS_BATCH_TYPE: &str = "events";

/// Capabilities this client offers in `session.hello` (§6.2): fragment reassembly, and the
/// prompt ack cadence.
pub const CLIENT_CAPABILITIES: &[&str] = &["frag", ACK_PROMPT];

/// The capability of the prompt ack cadence (§10.5): the client acks every 4 messages and
/// 2 s after an event frame, so the host sends at most 8 messages past its last ack or command
/// and stops pushing to a member whose ack is overdue, which then catches up with
/// `sync.resume`. A member that went away finds a few stale messages ahead of its next
/// welcome instead of up to the whole in-flight window.
pub const ACK_PROMPT: &str = "ack.prompt";
