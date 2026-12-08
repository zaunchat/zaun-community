//! Object shapes shared by command bodies, responses and events (specification §8–§10).
//!
//! Enum convention (§7): values the spec writes bare (`category`, `pause_joins`, …) or as
//! `{t, c}` use the tagged form `{"t": .., "c": ..}`. SPEC: values the spec writes as quoted
//! string alternatives (`"open" | "reviewing"`, `"invite" | "request"`, `"stored"`,
//! `"access_gained"`, and `"community"`/`"member"`/`"channel"` in the §10 JSON examples) are
//! plain JSON strings here, because the §10.1 and §10.3 examples show them that way. §7 says
//! every enum inside a body is tagged; the two rules disagree for these fields.

mod admission;
mod app_command;
mod audit;
mod automod;
mod bot;
mod channel;
mod community;
mod component;
mod embed;
mod expression;
mod interaction;
mod invite;
mod lockdown;
mod media;
mod member;
mod message;
mod presence;
mod report;
mod role;
mod sync;
mod voice;

pub(crate) use admission::check_newcomer_mask as admission_mask;
pub use admission::{
    AdmissionPolicy, InviteCreation, JoinRate, PolicyLevel, PolicySummary, PolicyView,
};
pub use app_command::{
    ApplicationCommand, Choice, ChoiceValue, CommandOption, CommandOverride, CommandPermissions,
    CommandTarget, CommandType, OptionType, applicable, check_answer_choice, check_commands,
    check_overrides, overrides_allow,
};
pub use audit::{AUDIT_ACTIONS, AuditChange, AuditEntry, AuditTarget};
pub use automod::{
    AutomodAction, AutomodRule, AutomodSource, AutomodTrigger, AutomodTriggerKind, check_actions,
    check_exempt_channels, check_exempt_roles, check_name, domain_ok,
};
pub use bot::events as bot_events;
pub use bot::{
    BotCard, BotKind, BotSource, BotState, Capabilities, ConfigKey, Grants, Manifest,
    ManifestLimits, SourceKind, config_key_ok, host_covers, host_matches, host_pattern_ok,
    local_address_ok,
};
pub use channel::{Channel, ChannelPosition, Override, OverrideTarget, Retention};
pub use community::{Binding, CommunityProfile, Empty, NewProfile, ReviewFailure, SignedRotation};
pub use component::{
    ActionRow, Button, ButtonStyle, Checkbox, CheckboxGroup, Component, Container, DefaultValue,
    DefaultValueKind, EntitySelect, FileComponent, FileUpload, Label, MediaGallery, MediaItem,
    RadioGroup, Section, SelectOption, Separator, StringSelect, TextDisplay, TextInput,
    TextInputStyle, Thumbnail, assign_ids, check_message_components, check_modal,
    component_attachments, find_interactive, modal_inputs,
};
pub use embed::{
    Embed, EmbedAuthor, EmbedField, EmbedFooter, EmbedType, EmbedVideo, VideoKind, check_embeds,
    check_link_previews, check_pictures, message_json_len, message_json_len_with, person_may_send,
};
pub use expression::{Expression, ExpressionKind};
pub use interaction::{
    Interaction, InteractionData, InteractionMetadata, InteractionType, MessageBody, OptionValue,
    OptionValueKind, Resolved, SubmittedInput, flags,
};
pub use invite::{AdmissionOverrides, InviteLink, InviteSummary, InviteUse};
pub use lockdown::{Lockdown, LockdownPublic, LockdownView, Restriction};
pub use media::MediaHints;
pub use member::{Admission, AdmissionVia, Avatar, Ban, Member};
pub use message::{
    Attachment, Availability, Mentions, Message, MessageKind, ReactionCount, UploadFailure,
};
pub use presence::{Activity, ActivityType};
pub use report::{
    Evidence, Outcome, Report, ReportCategory, ReportStatus, ReportTarget, Resolution,
};
pub use role::{COLOR_MAX, Role, RolePosition};
pub use sync::{ChannelAfter, ChannelCursor, ChannelFloor, ChannelHead, Cursors, Resync, Stream};
pub use voice::{IcePolicy, IceServer, Opaque, VoiceParticipant};
