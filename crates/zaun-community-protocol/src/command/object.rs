//! Object shapes shared by command bodies, responses and events (specification §8–§10).
//!
//! Enum convention (§7): values the spec writes bare (`category`, `pause_joins`, …) or as
//! `{t, c}` use the tagged form `{"t": .., "c": ..}`. SPEC: values the spec writes as quoted
//! string alternatives (`"open" | "reviewing"`, `"invite" | "request"`, `"stored"`,
//! `"access_gained"`, and `"community"`/`"member"`/`"channel"` in the §10 JSON examples) are
//! plain JSON strings here, because the §10.1 and §10.3 examples show them that way. §7 says
//! every enum inside a body is tagged; the two rules disagree for these fields.

mod admission;
mod audit;
mod channel;
mod community;
mod embed;
mod invite;
mod lockdown;
mod member;
mod message;
mod report;
mod role;
mod sync;
mod voice;

pub(crate) use admission::check_newcomer_mask as admission_mask;
pub use admission::{
    AdmissionPolicy, InviteCreation, JoinRate, PolicyLevel, PolicySummary, PolicyView,
};
pub use audit::{AUDIT_ACTIONS, AuditChange, AuditEntry, AuditTarget};
pub use channel::{Channel, ChannelPosition, Override, OverrideTarget, Retention};
pub use community::{Binding, CommunityProfile, Empty, NewProfile, SignedRotation};
pub use embed::{
    Embed, EmbedAuthor, EmbedField, EmbedFooter, check_embeds, check_pictures, message_json_len,
};
pub use invite::{AdmissionOverrides, InviteLink, InviteSummary, InviteUse};
pub use lockdown::{Lockdown, LockdownPublic, LockdownView, Restriction};
pub use member::{Admission, AdmissionVia, Ban, Member};
pub use message::{Attachment, Availability, Mentions, Message, ReactionCount, UploadFailure};
pub use report::{
    Evidence, Outcome, Report, ReportCategory, ReportStatus, ReportTarget, Resolution,
};
pub use role::{COLOR_MAX, Role, RolePosition};
pub use sync::{ChannelAfter, ChannelCursor, ChannelFloor, ChannelHead, Cursors, Resync, Stream};
pub use voice::{IcePolicy, IceServer, Opaque, VoiceParticipant};
