//! Client defaults: the text budget, the batch type and the offered capabilities.

/// Default per-message text budget (§5.1): 13 124, the largest frame text one SimpleX
/// message carries uncompressed to a post-quantum connection with `simplex-client`'s limits.
/// This crate does not depend on `simplex-client`; `zaun-host` checks at compile time that
/// this equals the budget it derives from `simplex_client::limits`.
pub const DEFAULT_TEXT_BUDGET: usize = 13_124;

/// `type` of the coalesced event batch envelope (§10.5).
pub const EVENTS_BATCH_TYPE: &str = "events";

/// Capabilities this client offers in `session.hello` (§6.2): fragment reassembly, the
/// prompt ack cadence, held pushes, counted digests, extended profiles and interaction
/// options.
pub const CLIENT_CAPABILITIES: &[&str] = &[
    "frag",
    ACK_PROMPT,
    PUSH_HOLD,
    ACTIVITY_COUNTS,
    PROFILES_EXTENDED,
    INTERACTION_OPTIONS,
    DMS_MEMBERS,
];

/// The capability of the prompt ack cadence (§10.5): the client acks every 4 messages and
/// 2 s after an event frame, so the host sends at most 8 messages past its last ack or command
/// and stops pushing to a member whose ack is overdue, which then catches up with
/// `sync.resume`. A member that went away finds a few stale messages ahead of its next
/// welcome instead of up to the whole in-flight window.
pub const ACK_PROMPT: &str = "ack.prompt";

/// The capability of held pushes (§10.5 "Holding pushes"): a host may hold a busy
/// connection's pushes for up to a second so they go together, in one SimpleX message,
/// instead of up to 100 ms. Its answers, voice, interactions and a member's own events are
/// never held.
pub const PUSH_HOLD: &str = "push.hold";

/// The capability of counted digests (§10.5 "Tiered push"): each `channel.activity` entry
/// also carries `messages` and `mentions`, the posts (and the posts mentioning the member) it
/// was not sent since the previous digest, so a client shows unread posts and mentions
/// without fetching the channel.
pub const ACTIVITY_COUNTS: &str = "activity.counts";

/// The capability of extended profiles (§8.3 "Profiles", §8.1 "Community pictures"): member
/// bios and banners (`member.profile.set`, `member.banner.upload`, `member.profile.reset`) and
/// the community's own icon and banner (`community.update`, `community.picture.upload`).
/// Offering it changes nothing the host sends; its echo in the welcome says the host has them.
pub const PROFILES_EXTENDED: &str = "profiles.extended";

/// The capability of interaction options (§8.14): a message answering a slash command carries
/// the options the invoker gave (`interaction_metadata.options`), so others can run it again.
/// Offering it changes nothing the host sends; its echo in the welcome says the host sends them.
pub const INTERACTION_OPTIONS: &str = "interaction.options";

/// The capability of direct-message requests between members (§8.15.1, ADR-0025):
/// `dm.request.*`, `dm.block.*` and `member.settings` `dm_requests`. Offering it changes nothing
/// the host sends; its echo in the welcome says the host takes requests.
pub const DMS_MEMBERS: &str = "dms.members";
