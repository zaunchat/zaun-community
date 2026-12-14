//! Plain data shared by the pipeline and handlers: the host, the envelope, the connection
//! and the changes a handler requests.

use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::event::RemovalReason;
use zaun_community_protocol::ids::{Challenge, DescriptorHash, HostId, Incarnation, RequestId};
use zaun_community_protocol::json::SignedJson;
use zaun_community_protocol::keys::PublicKey;

use crate::prelude::*;

/// The host's identity and limits.
#[derive(Debug)]
pub struct HostInfo {
    /// The host signing key.
    pub key: SecretKey,
    /// The host secret (`secret.key`): invitation secrets (§8.6) and secrets at rest.
    pub secret: crate::HostSecret,
    /// The host database's incarnation (§6.3), sent in every welcome.
    pub incarnation: Incarnation,
    /// Its public key.
    pub public: PublicKey,
    /// Its id.
    pub id: HostId,
    /// Per-message text budget.
    pub text_budget: usize,
    /// In-flight window.
    pub window: u32,
    /// Who may create communities.
    pub creation: crate::CreationPolicy,
    /// Attachment limits; `None` when the transport has no file server.
    pub attachments: Option<crate::AttachmentLimits>,
    /// The XFTP servers the transport downloads uploads from.
    pub file_servers: Vec<String>,
    /// The host's check of relay-only uploads' descriptions.
    pub relay_check: Option<crate::RelayCheck>,
    /// Voice; `None` when turned off.
    pub voice: Option<crate::VoiceConfig>,
    /// Bots; `None` when turned off (ADR-0019).
    pub bots: Option<crate::bot_policy::BotPolicy>,
    /// Where `bot.install` and `bot.update` read package bytes from.
    pub packages: crate::bot_policy::PackageSlot,
    /// Where `voice.join` reads changing TURN credentials from.
    pub ice_credentials: crate::IceCredentialSlot,
    /// Where an app-sent `source` is verified (the host's registry keys).
    pub sources: crate::bot_source::SourceSlot,
    /// Live presence (§10.5), in memory only.
    pub presences: std::cell::RefCell<crate::service::presence::state::Presences>,
    /// Posts and edits held for review bots (§8.13 "Review"), in memory only.
    pub reviews: std::cell::RefCell<crate::service::review::state::HeldReviews>,
    /// AutoMod's compiled rules per community (§8.17), in memory only.
    pub automod: std::cell::RefCell<crate::automod::AutomodCache>,
    /// Custom emoji and stickers (§8.16); `None` when turned off.
    pub expressions: Option<crate::expression_store::ExpressionLimits>,
    /// Where their images are kept.
    pub expression_store: crate::expression_store::ExpressionSlot,
    /// `message.search`'s budget on the writer connection (§8.5).
    pub search: crate::db::budget::Budget,
    /// What one search may spend.
    pub search_limits: crate::db::budget::Limits,
    /// The rate limits `session.welcome.limits.rate` reports (§12).
    pub rate: std::cell::RefCell<crate::service::ratelimit::rules::RateHints>,
}

/// The envelope fields a handler may need.
#[derive(Debug, Clone)]
pub struct EnvelopeInfo {
    /// The command `type`.
    pub kind: String,
    /// The `request_id`.
    pub request_id: Option<RequestId>,
    /// The envelope's `community_id`.
    pub community_id: Option<CommunityId>,
    /// The envelope's `channel_id`.
    pub channel_id: Option<ChannelId>,
}

/// The connection as the handler sees it (read-only).
#[derive(Debug, Clone)]
pub struct SessionInfo {
    /// The `connections.conn_id`.
    pub conn_id: i64,
    /// The current, unexpired, unconsumed challenge.
    pub challenge: Option<Challenge>,
    /// For a `session.hello` resent with the same `request_id` and body: the challenge its
    /// first send issued, while it is still the current one (§7.3), and the proof it was
    /// given.
    pub retried_hello: Option<(Challenge, Option<HelloProof>)>,
    /// The binding.
    pub binding: Option<(CommunityId, MemberId)>,
    /// The descriptor the client holds since this session's welcome (§6.2): responses leave
    /// out a pair with this hash.
    pub held_pair: Option<DescriptorHash>,
    /// A hosted bot's connection (`bot:`): it runs on the host, so its uploads are kept.
    pub local: bool,
}

/// The signed `HostSessionProof` of a welcome (§6.2) and what it names: a resend of the same
/// hello gets it again while the community and delegation epoch it names are unchanged,
/// instead of a new signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelloProof {
    /// The community it proves the host for.
    pub community_id: Option<CommunityId>,
    /// The delegation epoch it names.
    pub delegation_epoch: Option<u64>,
    /// The signed proof.
    pub proof: SignedJson,
}

/// Connection changes a handler requests; applied after the transaction commits.
#[derive(Debug, Clone, Default)]
pub struct SessionChanges {
    /// `session.hello`: the negotiated version and the new challenge.
    pub hello: Option<(u16, Challenge)>,
    /// `session.hello`: the proof its welcome carries.
    pub hello_proof: Option<HelloProof>,
    /// `session.hello`: the welcome lists `ack.prompt` (§10.5).
    pub prompt_acks: bool,
    /// `session.hello`: the welcome lists `push.hold` (§10.5).
    pub push_hold: bool,
    /// `session.hello`: the welcome lists `activity.counts` (§10.5).
    pub activity_counts: bool,
    /// The descriptor the client holds from now on: the one `session.hello`'s welcome gave or
    /// confirmed (`None` there clears it), or the one `community.create` sent.
    pub held_pair: Option<DescriptorHash>,
    /// The challenge was consumed (`community.create`, `invite.redeem`, §4.4).
    pub consume_challenge: bool,
    /// The connection is now bound (the `connections` row is already updated).
    pub bind: Option<(CommunityId, MemberId)>,
    /// `migration.reauth` replaced this stale connection of the member (its row is already
    /// deleted): it is dropped and closed.
    pub replaced: Option<i64>,
    /// The binding ended (leave); the connection closes after a grace period.
    pub end_binding: bool,
    /// This host stopped operating the community (`community.descriptor.publish` naming
    /// another host, or none): after the journaled events are flushed, every connection bound
    /// to it closes after a grace period.
    pub end_community: Option<CommunityId>,
    /// `sync.ack` cursors for flow control.
    pub ack: Option<(u64, Vec<(ChannelId, u64)>)>,
    /// `sync.resume`: the member caught up, lift a stall.
    pub resynced: bool,
    /// Other members whose binding ended (kick, ban): their live connection gets these
    /// envelope texts (`member.removed`, `BANNED`), then closes like an ended binding, but
    /// waits for the client's next hello first (`REMOVED_KEEP_MS`) to tell it again why.
    pub removed: Vec<(CommunityId, MemberId, RemovalReason, Vec<String>)>,
    /// `attachment.download`: send this file on the connection after the response, from the
    /// member's upload when it is relay-only.
    /// `expression.fetch`: big images (§8.16) to send on the connection as files after the
    /// response, by SHA3-256.
    pub send_images: Vec<[u8; 32]>,
    pub send_file: Option<(
        crate::transport::FileRef,
        Option<crate::transport::RelayFile>,
    )>,
    /// Adapter controls to emit after the response (hosted bots load, stop, close).
    pub controls: Vec<crate::transport::Control>,
    /// `message.send` / `message.edit` held for review (§8.13 "Review"): nothing is answered
    /// now; the engine hands it to the review bots after commit.
    pub(crate) hold: Option<Box<crate::service::review::state::Hold>>,
    /// Edits: each `message.updated` (community, channel, sequence) and the text before it,
    /// which bots that read the message whole get as `before` (§8.13). Kept in memory
    /// until the event is distributed, never stored.
    pub(crate) edit_before: Vec<(CommunityId, ChannelId, u64, String)>,
    /// The command is refused with this error, but what the handler wrote stays: AutoMod's
    /// `BLOCKED` (§8.17) keeps its alerts, timeouts and audit entries. The refusal is
    /// recorded for resends in the same transaction.
    pub(crate) refusal: Option<ErrorBody>,
}

/// A live event to push after commit (never stored).
#[derive(Debug, Clone)]
pub struct LiveEvent {
    /// The community.
    pub community: CommunityId,
    /// Who receives it (resolved after commit).
    pub audience: Audience,
    /// The event envelope JSON (no `sequence`).
    pub json: String,
}
