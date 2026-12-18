//! Defaults for a new community and the host's session parameters.

use serde_json::{Map, Value};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::command::object::InviteCreation;
use zaun_community_protocol::limits;
use zaun_community_protocol::signed::{AdmissionMode, AdmissionSummary, VerificationLevel};

use crate::repo::admission::PolicyRecord;

/// `@everyone`'s permissions in a new community.
// SPEC: the specification fixes no default for `@everyone`. Conservative choice: see and read
// channels, post, react, embed links, attach files, invite, change one's own nickname, and connect
// and speak in voice channels, send video there, use bots' commands; nothing administrative, no mass mentions.
pub const EVERYONE: P = P::VIEW_CHANNEL
    .union(P::READ_MESSAGE_HISTORY)
    .union(P::SEND_MESSAGES)
    .union(P::ADD_REACTIONS)
    .union(P::EMBED_LINKS)
    .union(P::ATTACH_FILES)
    .union(P::CREATE_INVITE)
    .union(P::CHANGE_NICKNAME)
    .union(P::CONNECT)
    .union(P::SPEAK)
    // Camera video and screen share in voice channels (specification §8.12).
    .union(P::STREAM)
    // permissions.md §1.1: bots' commands and components are open to everyone by default.
    .union(P::USE_APPLICATION_COMMANDS);

/// The name of the text channel every new community starts with.
pub const GENERAL: &str = "general";

/// Capabilities this host supports (§6.2); `voice` too when voice is on. `embeds`: the host
/// keeps message embeds (§8.5); a host without it ignores them, so a client sends embeds only
/// when the welcome lists it. `members.lazy` (zaun-host 0.11.0): `member.get_many`, paged
/// `presence.list` with member objects, and `member_count` in the snapshot, so a client of a
/// large community loads the members it shows instead of every member. `ack.prompt` (after
/// zaun-host 0.11.0): the client acks every 4 messages and 2 s after an event frame, so the
/// host sends at most a few messages past its last ack and stops pushing to a member whose ack
/// is overdue (§10.5, `conn/flow.rs`). `push.hold` (after zaun-host 0.11.0): a busy
/// connection's pushes wait up to a second to go together in one SimpleX message (§10.5
/// "Holding pushes"). `activity.counts` (after zaun-host 0.11.0): `channel.activity` entries
/// carry the posts and mentions not sent (§10.5 "Tiered push"). `profiles.extended` and
/// `interaction.options` (zaun-host 0.13.0): bios, banners and community pictures, and the
/// options of a command in its answers' metadata. `dms.members` (zaun-host 0.15.0):
/// direct-message requests between members (§8.15.1).
pub const CAPABILITIES: &[&str] = &[
    "frag",
    "kind.announcement",
    "embeds",
    "members.lazy",
    ACK_PROMPT,
    PUSH_HOLD,
    ACTIVITY_COUNTS,
    PROFILES_EXTENDED,
    INTERACTION_OPTIONS,
    DMS_MEMBERS,
];

/// The prompt ack cadence's capability (§10.5).
pub const ACK_PROMPT: &str = "ack.prompt";

/// Held pushes' capability (§10.5 "Holding pushes").
pub const PUSH_HOLD: &str = "push.hold";

/// Counted digests' capability (§10.5 "Tiered push").
pub const ACTIVITY_COUNTS: &str = "activity.counts";

/// Extended profiles' capability (zaun-host 0.13.0): member bios and banners, and the
/// community's own icon and banner (§8.3 "Profiles", §8.1 "Community pictures").
pub const PROFILES_EXTENDED: &str = "profiles.extended";

/// Interaction options' capability (zaun-host 0.13.0): `interaction_metadata.options` (§8.14).
pub const INTERACTION_OPTIONS: &str = "interaction.options";

/// Direct-message requests' capability (zaun-host 0.15.0, §8.15.1, ADR-0025).
pub const DMS_MEMBERS: &str = "dms.members";

/// The admission policy of a new community: the governance.md preset named by the owner's
/// descriptor `admission_summary.level`, with approval also required when its mode is
/// `approval required`.
// SPEC: specification §8.9 does not say how a new community's policy is chosen; following the
// owner's signed summary keeps the host's enforcement and the public claim aligned.
#[must_use]
pub fn policy(summary: AdmissionSummary) -> PolicyRecord {
    const MIN: u64 = 60;
    const HOUR: u64 = 3_600;
    const DAY: u64 = 24 * HOUR;
    let medium_mask = P::EMBED_LINKS
        .union(P::ATTACH_FILES)
        .union(P::MENTION_EVERYONE)
        .union(P::CREATE_INVITE)
        .union(P::CREATE_THREADS);
    let (preset, approval, waiting, probation, mask, rate, creation) = match summary.level {
        VerificationLevel::None => (
            "none",
            false,
            0,
            0,
            P::empty(),
            120,
            InviteCreation::Permission,
        ),
        VerificationLevel::Low => (
            "low",
            false,
            0,
            HOUR,
            P::MENTION_EVERYONE,
            60,
            InviteCreation::Permission,
        ),
        VerificationLevel::Medium => (
            "medium",
            false,
            10 * MIN,
            DAY,
            medium_mask,
            30,
            InviteCreation::Active,
        ),
        VerificationLevel::High => (
            "high",
            true,
            10 * MIN,
            7 * DAY,
            medium_mask | P::CONNECT,
            10,
            InviteCreation::Moderators,
        ),
        VerificationLevel::Highest => (
            "highest",
            true,
            30 * MIN,
            14 * DAY,
            medium_mask | P::CONNECT | P::ADD_REACTIONS,
            5,
            InviteCreation::Moderators,
        ),
    };
    PolicyRecord {
        preset: preset.to_owned(),
        requires_approval: approval || summary.mode == AdmissionMode::ApprovalRequired,
        waiting_period_s: waiting,
        probation_period_s: probation,
        newcomer_restrictions: mask,
        invite_creation: creation,
        joins_per_hour: rate,
        pending_cap: 1_000,
        pending_ttl_s: 7 * DAY,
    }
}

/// The effective limits reported in `session.welcome.limits` (§6.2): only the v1 names
/// (`max_frame`, `max_command`, `in_flight_window`) whose value on this host differs from the
/// §12 default. This engine always uses the §12 frame and command limits.
#[must_use]
pub fn limits(window: u32) -> Map<String, Value> {
    let mut map = Map::new();
    if window != limits::IN_FLIGHT_DEFAULT {
        map.insert("in_flight_window".into(), Value::from(window));
    }
    map
}
