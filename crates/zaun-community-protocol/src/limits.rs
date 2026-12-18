//! Protocol limits (specification §5.2, §10.5, §12). Hosts may be stricter and report the
//! effective values in `session.welcome.limits`.
//!
//! Human-text limits count Unicode scalar values; each also has a byte ceiling of 4× that.

/// Protocol version defined by this crate (specification §1.1).
pub const PROTOCOL_VERSION: u16 = 1;

/// Maximum reassembled envelope in bytes.
pub const MAX_FRAME: usize = 131_072;
/// Maximum command envelope, except `community.create` and `community.descriptor.publish`.
pub const MAX_COMMAND: usize = 65_536;
/// Fragments per frame.
pub const MAX_FRAGMENTS: usize = 32;
/// Milliseconds from the first to the last fragment before a reassembly is discarded.
pub const FRAGMENT_TIMEOUT_MS: u64 = 60_000;
/// Open reassemblies per connection; a further one discards the oldest.
pub const MAX_OPEN_REASSEMBLIES: usize = 4;
/// Unlisted variable-length fields in canonical encodings (specification §3.1).
pub const MAX_CANONICAL_FIELD: usize = 65_536;

/// Default in-flight window in SMP messages per member.
pub const IN_FLIGHT_DEFAULT: u32 = 48;
/// Lowest configurable in-flight window (the largest frame must fit).
pub const IN_FLIGHT_MIN: u32 = 32;
/// Highest configurable in-flight window (half the 128-message SMP queue stays free).
pub const IN_FLIGHT_MAX: u32 = 64;

/// Community name length (scalars).
pub const COMMUNITY_NAME: (usize, usize) = (2, 100);
/// Community description, maximum scalars.
pub const COMMUNITY_DESCRIPTION_MAX: usize = 1_000;
/// Channel name length.
pub const CHANNEL_NAME: (usize, usize) = (1, 100);
/// Channel topic, maximum scalars.
pub const CHANNEL_TOPIC_MAX: usize = 1_024;
/// Role name length.
pub const ROLE_NAME: (usize, usize) = (1, 100);
/// Member display name length.
pub const DISPLAY_NAME: (usize, usize) = (1, 32);
/// Message content length. The content may be empty when the message has an attachment or
/// an embed (§8.5).
pub const MESSAGE_CONTENT: (usize, usize) = (1, 4_000);
/// Moderation reason, maximum scalars.
pub const REASON_MAX: usize = 512;
/// Report resolution `note`, maximum scalars.
pub const REPORT_NOTE_MAX: usize = 512;
/// Presence `activity`, maximum scalars.
pub const ACTIVITY_MAX: usize = 128;
/// The most JSON bytes of `interaction_metadata.options` (§8.14): a command's options over it
/// are left out of the metadata.
pub const INTERACTION_OPTIONS_MAX: usize = 2_048;
/// A member's bio (`member.profile.set`, §8.3 "Profiles"), maximum scalars.
pub const BIO_MAX: usize = 190;
/// Line breaks a bio may hold.
pub const BIO_LINES_MAX: usize = 8;

/// Why `bio` is not a bio (§8.3 "Profiles"): it must be 1–[`BIO_MAX`] scalars with nothing to
/// trim at either end, at most [`BIO_LINES_MAX`] line breaks (`\n`), and no other control
/// character (C0, DEL, C1) nor a bidirectional override or isolate.
///
/// # Errors
/// What is wrong, in words.
pub fn check_bio(bio: &str) -> Result<(), &'static str> {
    if bio.is_empty() || bio.trim() != bio {
        return Err("must be trimmed and not empty");
    }
    if !text_within(bio, (1, BIO_MAX)) {
        return Err("too long");
    }
    if bio.chars().filter(|c| *c == '\n').count() > BIO_LINES_MAX {
        return Err("too many lines");
    }
    let bad = |c: char| {
        (c.is_control() && c != '\n')
            || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
    };
    if bio.chars().any(bad) {
        return Err("control characters");
    }
    Ok(())
}
/// Largest role colour, `0xFFFFFF` (§8.4).
pub const COLOR_MAX: u32 = 0x00FF_FFFF;
/// Most message ids in one `messages.bulk_deleted` event (§9.2).
pub const BULK_DELETE_MAX: usize = 1_000;
/// Emoji, maximum bytes.
pub const EMOJI_MAX_BYTES: usize = 64;
/// Distinct reaction emoji per message.
pub const REACTIONS_PER_MESSAGE: usize = 20;
/// `reaction.list`'s default page size (§8.5); at most `PAGE_SMALL`.
pub const REACTIONS_PAGE: usize = 25;
/// Pinned messages per channel (§8.5 `message.pin`): one more is `CONFLICT{limit_reached}`.
pub const PINS_PER_CHANNEL: usize = 250;
/// Page size: `channel.pins` (§8.5), and its default.
pub const PINS_PAGE: usize = 50;
/// Roles per community, including `@everyone`.
pub const ROLES_PER_COMMUNITY: usize = 250;
/// Roles per member.
pub const ROLES_PER_MEMBER: usize = 250;
/// Channels per community, including categories.
pub const CHANNELS_PER_COMMUNITY: usize = 500;
/// Overrides per channel.
pub const OVERRIDES_PER_CHANNEL: usize = 100;
/// Permission overrides per command, and bot-wide per bot (§8.14).
pub const COMMAND_OVERRIDES_MAX: usize = 100;
/// `bot.logs` page size, and its maximum (§8.13).
pub const BOT_LOGS_PAGE: usize = 50;
/// `bot.logs` `limit` at most.
pub const BOT_LOGS_PAGE_MAX: usize = 200;
/// Member mentions per message.
pub const MENTION_MEMBERS: usize = 50;
/// Role mentions per message.
pub const MENTION_ROLES: usize = 20;
/// Page size: `message.history`, `audit.list`, `invite.list`, `invite.uses`, `member.bans`,
/// `membership.pending`, `report.list`.
pub const PAGE_SMALL: usize = 100;
/// Page size: `member.list`, `sync.events`.
pub const PAGE_LARGE: usize = 200;
/// Page size: `community.rotations` (§8.1).
pub const ROTATIONS_PAGE: usize = 4;
/// Page size: `message.search` hits (§8.5), and its default.
pub const SEARCH_PAGE: usize = 25;
/// `message.search` `content`, in scalars.
pub const SEARCH_CONTENT_MAX: usize = 256;
/// `message.search`: words and phrases in `content`.
pub const SEARCH_TERMS_MAX: usize = 10;
/// `message.search`: least scalars of a prefix's last word before its `*`; a shorter prefix
/// is `BAD_REQUEST{field: "content"}`.
pub const SEARCH_PREFIX_MIN: usize = 3;
/// `message.search`: entries of each of `author_ids` and `mentions`.
pub const SEARCH_MEMBERS_MAX: usize = 10;
/// `message.search`: entries of `channel_ids`.
pub const SEARCH_CHANNELS_MAX: usize = 25;
/// `message.search`: terms plus the entries of every filter list, together.
pub const SEARCH_FILTERS_MAX: usize = 32;
/// `message.search`: matches counted exactly; above it `total` is this and `total_capped`.
pub const SEARCH_TOTAL_CAP: u32 = 1_000;
/// `message.search` `relevance`: the newest readable matches ranked; its pages end there.
pub const SEARCH_RELEVANCE_POOL: u32 = 500;
/// `message.search`: highlight ranges per hit.
pub const SEARCH_HIGHLIGHTS_MAX: usize = 32;
/// `message.search`: `cursor` bytes.
pub const SEARCH_CURSOR_MAX: usize = 32;
/// `sync.resume`: channels per request (as many as a community may have).
pub const RESUME_CHANNELS: usize = 500;
/// `sync.resume`: events per stream.
pub const RESUME_EVENTS_PER_STREAM: usize = 50;
/// `sync.snapshot` page.
pub const SNAPSHOT_PAGE: usize = 100;
/// Invite `max_uses` upper bound (0 means unlimited).
pub const INVITE_MAX_USES: u32 = 100_000;
/// Invite expiry upper bound in milliseconds (30 days).
pub const INVITE_EXPIRY_MAX_MS: u64 = 30 * DAY_MS;
/// Slowmode upper bound in seconds.
pub const SLOWMODE_MAX_S: u32 = 21_600;
/// Timeout upper bound in milliseconds (28 days).
pub const TIMEOUT_MAX_MS: u64 = 28 * DAY_MS;
/// Ban message-deletion window upper bound in milliseconds (7 days).
pub const BAN_DELETE_WINDOW_MAX_MS: u64 = 7 * DAY_MS;
/// Idempotency record retention lower bound in milliseconds.
pub const IDEMPOTENCY_RETENTION_MS: u64 = DAY_MS;
/// Member stream retention (default) in milliseconds: 30 days, at least 7.
pub const MEMBER_STREAM_RETENTION_MS: u64 = 30 * DAY_MS;
/// Member stream retention (default) in events per member: 10 000, at least 1 000.
pub const MEMBER_STREAM_EVENTS: u64 = 10_000;
/// Unbound connection deadline (default) in milliseconds.
pub const UNBOUND_DEADLINE_MS: u64 = 10 * 60_000;
/// Pending members per community.
pub const PENDING_PER_COMMUNITY: usize = 1_000;
/// Pending expiry upper bound in milliseconds (30 days); default 7 days.
pub const PENDING_EXPIRY_MAX_MS: u64 = 30 * DAY_MS;
/// Membership request note, maximum scalars.
pub const REQUEST_NOTE_MAX: usize = 500;
/// Suspension upper bound in milliseconds (90 days), or until restored.
pub const SUSPENSION_MAX_MS: u64 = 90 * DAY_MS;
/// Lockdown duration bounds in milliseconds per `enable` (60 s – 7 days).
pub const LOCKDOWN_MS: (u64, u64) = (60_000, 7 * DAY_MS);
/// Largest lockdown `newcomer_window_s`: 30 days, in seconds (§8.10).
pub const NEWCOMER_WINDOW_MAX_S: u64 = 30 * DAY_MS / 1000;
/// Report description, maximum scalars.
pub const REPORT_DESCRIPTION_MAX: usize = 2_000;
/// Report evidence, maximum messages.
pub const REPORT_EVIDENCE_MAX: usize = 20;
/// A review bot's `BLOCKED` or flag reason, maximum scalars (longer is cut, §8.13 "Review").
pub const BLOCKED_REASON_MAX: usize = 200;
/// Default time a review bot has for its verdict on one post or edit, ms (`[bots]
/// review_timeout_ms`, within [`REVIEW_TIMEOUT_MS`]).
pub const REVIEW_TIMEOUT_DEFAULT_MS: u64 = 3_000;
/// Bounds of `[bots] review_timeout_ms`.
pub const REVIEW_TIMEOUT_MS: (u64, u64) = (100, 10_000);
/// Posts and edits held for review at once, per member and per community (§8.13
/// "Review"); beyond them the community's `review_failure` applies.
pub const REVIEW_HELD_MAX: (usize, usize) = (5, 200);
/// `sync.ack` channels (as many as a community may have).
pub const ACK_CHANNELS: usize = 500;
/// Minimum interval between signals per member per channel, in milliseconds.
pub const SIGNAL_INTERVAL_MS: u64 = 3_000;
/// `last_n` history bounds.
pub const LAST_N: (u32, u32) = (1, 10_000);
/// Descriptor icon, maximum bytes (PNG or WebP).
pub const ICON_MAX: usize = 49_152;
/// `session.hello` capabilities: count and bytes each.
pub const CAPABILITIES: (usize, usize) = (32, 64);

/// Attachment file name, scalars.
pub const ATTACHMENT_NAME: (usize, usize) = (1, 255);
/// Attachment media type, bytes.
pub const ATTACHMENT_MIME_MAX: usize = 127;
/// Largest attachment the protocol allows, in bytes (XFTP's 1 GiB); hosts set lower limits.
pub const ATTACHMENT_SIZE_MAX: u64 = 1 << 30;
/// Attachments per message.
pub const ATTACHMENTS_PER_MESSAGE: usize = 10;
/// An attachment's `width` and `height` hints, pixels.
pub const MEDIA_DIMENSION_MAX: u32 = 16_384;
/// An attachment's `preview` (a ThumbHash), bytes.
pub const MEDIA_PREVIEW_MAX: usize = 64;
/// A relay-only upload's sender description, bytes: a 1 GiB file's 257 chunks take about
/// 39 KB, and the command stays within its 65 536-byte envelope.
pub const ATTACHMENT_DESCRIPTION_MAX: usize = 49_152;

/// Embeds per message (§8.5).
pub const EMBEDS_PER_MESSAGE: usize = 10;
/// Embed `title`, scalars.
pub const EMBED_TITLE: (usize, usize) = (1, 256);
/// Embed `description`, scalars.
pub const EMBED_DESCRIPTION: (usize, usize) = (1, 4_096);
/// Embed `url` and `author.url`, maximum bytes.
pub const EMBED_URL_MAX: usize = 2_048;
/// Embed `author.name`, scalars.
pub const EMBED_AUTHOR_NAME: (usize, usize) = (1, 256);
/// Embed `footer.text`, scalars.
pub const EMBED_FOOTER_TEXT: (usize, usize) = (1, 2_048);
/// Fields per embed.
pub const EMBED_FIELDS: usize = 25;
/// Embed field `name`, scalars.
pub const EMBED_FIELD_NAME: (usize, usize) = (1, 256);
/// Embed field `value`, scalars.
pub const EMBED_FIELD_VALUE: (usize, usize) = (1, 1_024);
/// A link preview's (`type: "link"`) `description`, scalars.
pub const LINK_DESCRIPTION: (usize, usize) = (1, 350);
/// A link preview's `site_name`, scalars.
pub const LINK_SITE_NAME: (usize, usize) = (1, 256);
/// The text of all of a message's embeds together (titles, descriptions, field names and
/// values, author names, footer texts), scalars.
pub const EMBED_TEXT_TOTAL: usize = 6_000;

/// A message's `content` and `embeds` together, as JSON bytes the host writes them
/// ([`message_json_len`](crate::command::object::message_json_len)), so that every message,
/// message event and report fits a page. One `message.send` never exceeds it (its envelope is
/// at most [`MAX_COMMAND`]); an edit that adds long content beside large stored embeds can.
pub const MESSAGE_JSON_MAX: usize = 65_536;
/// The items of one paged response (`message.history` messages, `sync.events` events,
/// `report.list` reports; for `sync.resume`, the whole body), as JSON bytes: below
/// [`MAX_FRAME`] by enough for the envelope, so a page always fits one frame. A host stops
/// before it would exceed this and signals the rest (`has_more`, `next`); it always keeps the
/// first item, except in `sync.resume`, whose streams continue with `sync.events`.
pub const PAGE_BYTES: usize = MAX_FRAME - 4_096;
/// The evidence snapshots (content and embeds as JSON) one rendered report carries; the
/// first snapshot always goes, and `evidence_next` names where the rest continue.
pub const REPORT_SNAPSHOT_BYTES: usize = MESSAGE_JSON_MAX;

/// One day in milliseconds.
pub const DAY_MS: u64 = 86_400_000;

/// Largest `key_package` of `voice.join`, decoded bytes (opaque to the host; the media
/// layer's packages are 4 680 bytes).
pub const VOICE_KEY_PACKAGE_MAX: usize = 6_144;
/// Largest `data` of `voice.signal`, decoded bytes: a sealed signal (ADR-0018 §6), up to
/// 8 192 bytes of SDP or ICE sealed to the target's key package and signed, 12 712 bytes.
pub const VOICE_SIGNAL_MAX: usize = crate::crypto::voice::SIGNAL_WIRE_MAX;
/// Largest `sender_keys` of `voice.keys`, decoded bytes: the sender's signed message for one
/// epoch, the same for every recipient (the media layer's are at most 5 468 bytes).
pub const VOICE_SENDER_KEYS_MAX: usize = 6_144;
/// Largest `wrapped` key of one `voice.keys` entry, decoded bytes (the media layer's are
/// 1 168 bytes).
pub const VOICE_WRAPPED_KEY_MAX: usize = 1_536;
/// The most participants a voice channel can have on any host (`mesh_max` ≤ this). Every
/// participant's key package and member public key, the joiner's included, are in the
/// `voice.join` response, which must fit in [`MAX_FRAME`] (10 base64 packages of
/// [`VOICE_KEY_PACKAGE_MAX`] bytes and 10 member keys are about 106 KiB), and one
/// `voice.keys` for the whole mesh must fit in [`MAX_COMMAND`].
pub const VOICE_MESH_MAX: u32 = 10;
/// `user_limit` of a voice channel.
pub const VOICE_USER_LIMIT: (u32, u32) = (1, 99);
/// `bitrate` of a voice channel, bits per second: the Opus bitrate every participant
/// encodes its audio at. 8 000 still carries intelligible wideband speech on a poor link;
/// above 128 000 Opus is transparent even for stereo music, and in a mesh every participant
/// uploads one copy per other participant (nine at [`VOICE_MESH_MAX`], about 1.2 Mbit/s at
/// the top), so more would cost uplink and gain nothing audible.
pub const VOICE_BITRATE: (u32, u32) = (8_000, 128_000);
/// The `bitrate` of a voice channel that never set one: fullband stereo speech and music at
/// good quality, about 0.6 Mbit/s of uplink in a full mesh.
pub const VOICE_BITRATE_DEFAULT: u32 = 64_000;
/// Most ICE servers a host lists in `voice.join`.
pub const ICE_SERVERS_MAX: usize = 8;
/// Longest ICE server URL, username or credential, in bytes.
pub const ICE_FIELD_MAX: usize = 256;

// Encrypted channels (ADR-0023). MLS objects are opaque bytes here (`crypto::mls`); sizes are
// decoded bytes, and base64 in JSON adds a third. Measured with the Zaun suite: a key package
// is 11 213 B; a commit with an update path costs about 1.2 KB per member (one X-Wing
// ciphertext each), a removal in a 64-member group about 80 KB.

/// Most members of an encrypted channel's group: a removal's commit must fit in one frame.
pub const E2EE_MEMBERS_MAX: usize = 64;
/// Largest `sealed` of a message (an MLS application message): 4 000 scalars of content,
/// embeds and file keys, plus the sender's 3 374-byte signature.
pub const E2EE_SEALED_MAX: usize = 32_768;
/// Largest key package (`e2ee.key_packages.publish`).
pub const E2EE_KEY_PACKAGE_MAX: usize = 14_336;
/// Most key packages in one `e2ee.key_packages.publish` (three fit in [`MAX_COMMAND`]).
pub const E2EE_KEY_PACKAGES_PER_PUBLISH: usize = 3;
/// Most unused key packages the host keeps for a member; older ones are dropped first.
pub const E2EE_KEY_PACKAGES_HELD: usize = 12;
/// Below this many unused key packages the host asks the member for more
/// (`e2ee.key_packages.low`).
pub const E2EE_KEY_PACKAGES_LOW: usize = 4;
/// Most members one commit adds. An add-only commit carries no update path, so three key
/// packages and a welcome stay well inside a frame.
pub const E2EE_ADDS_PER_COMMIT: usize = 3;
/// Largest `commit` of `e2ee.commit` and `e2ee.committed`.
pub const E2EE_COMMIT_MAX: usize = 86_016;
/// Largest signed `group_info` of `e2ee.commit` and `e2ee.group.create`.
pub const E2EE_GROUP_INFO_MAX: usize = 6_144;
/// Largest `welcome` of `e2ee.commit` (for at most [`E2EE_ADDS_PER_COMMIT`] joiners).
pub const E2EE_WELCOME_MAX: usize = 16_384;
/// Largest initial ratchet tree of `e2ee.group.create` (the creator alone).
pub const E2EE_INITIAL_TREE_MAX: usize = 16_384;
/// The ratchet tree is served in pages of this many bytes (`e2ee.group.get`).
pub const E2EE_TREE_PAGE: usize = 65_536;
const _: () = assert!(
    (E2EE_COMMIT_MAX + E2EE_GROUP_INFO_MAX).div_ceil(3) * 4 + 1_024 <= MAX_FRAME,
    "an e2ee.commit must fit in one frame"
);
const _: () = assert!(
    E2EE_KEY_PACKAGES_PER_PUBLISH * E2EE_KEY_PACKAGE_MAX.div_ceil(3) * 4 + 1_024 <= MAX_COMMAND,
    "an e2ee.key_packages.publish must fit in a command"
);

/// The largest `count` of an anonymous `signal.typing` (§10.5): 3 means "three or more", so
/// a larger channel never learns exactly how many are typing.
pub const TYPING_COUNT_CAP: u32 = 3;

/// A typist leaves its channel's list this long after its last `signal.typing` (§10.5); a
/// client refreshes every 3 s while typing goes on.
pub const TYPING_TTL_MS: u64 = 6_000;

/// Bot package header, manifest and component sizes, bytes (§4.9).
pub const BOT_HEADER_MAX: usize = 4_096;
/// The manifest JSON inside a bot package, bytes.
pub const BOT_MANIFEST_MAX: usize = 65_536;
/// The WebAssembly component inside a bot package, bytes.
pub const BOT_COMPONENT_MAX: usize = 64 << 20;
/// A bot's `description`, scalars.
pub const BOT_DESCRIPTION_MAX: usize = 400;
/// Network hosts a bot may ask for.
pub const BOT_NETWORK_HOSTS: usize = 32;
/// Settings a bot may declare (`config`).
pub const BOT_CONFIG_KEYS: usize = 32;
/// A setting's value or default, bytes.
pub const BOT_CONFIG_VALUE_MAX: usize = 4_096;
/// `local_network` addresses a bot may ask for.
pub const BOT_LOCAL_NETWORK: usize = 8;
/// A bot's key-value storage quota, bytes.
pub const BOT_STORAGE_MAX: u64 = 1 << 30;
/// Bots per community.
pub const BOTS_PER_COMMUNITY: usize = 50;
/// A registry's name on a bot card (`source.registry_name`), scalars.
pub const REGISTRY_NAME: (usize, usize) = (1, 64);
/// The registry catalog attachment of a `bot.install` or `bot.update` `source`, bytes: the bot
/// registry's own cap on `catalog.json`. The catalog travels as a stored attachment, not inline,
/// because a real catalog outgrows [`MAX_COMMAND`] after a few dozen bots.
pub const BOT_SOURCE_CATALOG_MAX: u64 = 16 << 20;
/// The registry history attachment of a `source` (`history/<app_id>.json`), bytes.
pub const BOT_SOURCE_HISTORY_MAX: u64 = 16 << 20;
/// A `source.signature`, bytes: the 4,499 base64url characters of a 3,374-byte composite
/// signature, with room for the trailing whitespace a `catalog.json.sig` file may end with.
pub const BOT_SOURCE_SIGNATURE_MAX: usize = 4_608;

/// Application commands per bot: `CHAT_INPUT`, `USER`, `MESSAGE` (§8.14).
pub const APP_COMMANDS: (usize, usize, usize) = (100, 15, 15);
/// Command and option `name`, scalars.
pub const APP_COMMAND_NAME: (usize, usize) = (1, 32);
/// Command and option `description` (`CHAT_INPUT`), scalars.
pub const APP_COMMAND_DESCRIPTION: (usize, usize) = (1, 100);
/// Options per command or subcommand, and choices per option.
pub const APP_COMMAND_OPTIONS: usize = 25;
/// Choice `name` and string `value`, scalars.
pub const APP_CHOICE_TEXT: (usize, usize) = (1, 100);
/// All names, descriptions, choice names and values of one command, scalars.
pub const APP_COMMAND_TEXT_TOTAL: usize = 8_000;
/// String option `min_length` / `max_length` bound.
pub const APP_OPTION_LENGTH_MAX: u32 = 6_000;
/// Localized names per field.
pub const APP_LOCALIZATIONS: usize = 50;

/// Interaction answer deadline, ms (§8.14).
pub const INTERACTION_ANSWER_MS: u64 = 3_000;
/// Follow-ups, edits and modal submits are accepted this long after the interaction, ms.
pub const INTERACTION_LIFETIME_MS: u64 = 15 * 60_000;
/// Follow-ups per interaction.
pub const INTERACTION_FOLLOWUPS: usize = 10;
/// Autocomplete choices.
pub const AUTOCOMPLETE_CHOICES: usize = 25;

/// Component `custom_id`, bytes.
pub const COMPONENT_CUSTOM_ID: (usize, usize) = (1, 100);
/// Top-level action rows of a message without `IS_COMPONENTS_V2`.
pub const COMPONENT_ROWS: usize = 5;
/// Buttons per action row.
pub const COMPONENT_ROW_BUTTONS: usize = 5;
/// Components in one message, counting nested ones.
pub const COMPONENTS_TOTAL: usize = 40;
/// Button `label`, scalars.
pub const BUTTON_LABEL_MAX: usize = 80;
/// Select options.
pub const SELECT_OPTIONS: usize = 25;
/// Select option `label`, `value`, `description`, scalars.
pub const SELECT_OPTION_TEXT: usize = 100;
/// Select `placeholder`, scalars.
pub const SELECT_PLACEHOLDER_MAX: usize = 150;
/// Text input value and length bounds, scalars.
pub const TEXT_INPUT_MAX: u32 = 4_000;
/// Text input `placeholder`, scalars.
pub const TEXT_INPUT_PLACEHOLDER_MAX: usize = 100;
/// All text displays of one message or modal together, scalars.
pub const TEXT_DISPLAY_TOTAL: usize = 4_000;
/// Section text displays.
pub const SECTION_TEXTS: (usize, usize) = (1, 3);
/// Media description, scalars.
pub const MEDIA_DESCRIPTION_MAX: usize = 1_024;
/// Media gallery items.
pub const MEDIA_GALLERY_ITEMS: (usize, usize) = (1, 10);
/// Modal `title`, scalars.
pub const MODAL_TITLE: (usize, usize) = (1, 45);
/// Top-level modal items.
pub const MODAL_ITEMS: (usize, usize) = (1, 5);
/// Label `label` and `description`, scalars.
pub const LABEL_TEXT: (usize, usize) = (45, 100);
/// Files in one file upload.
pub const FILE_UPLOAD_MAX: u32 = 10;
/// Radio group options.
pub const RADIO_OPTIONS: (usize, usize) = (2, 10);
/// Checkbox group options.
pub const CHECKBOX_OPTIONS: (usize, usize) = (1, 10);

/// New DMs one bot may open per minute (§8.15).
pub const DM_OPENS_PER_MINUTE: usize = 10;
/// Messages a bot may write into a DM per hour while the member has never written in it.
pub const DM_UNANSWERED_PER_HOUR: usize = 5;
/// Direct-message requests one member may send per hour in a community (§8.15.1).
pub const DM_REQUESTS_PER_HOUR: usize = 10;
/// Pending requests one member may have sent at once in a community (§8.15.1).
pub const DM_REQUESTS_PENDING_MAX: usize = 20;
/// How long an unanswered request lives, ms: 14 days (§8.15.1).
pub const DM_REQUEST_TTL_MS: u64 = 14 * 24 * 60 * 60 * 1000;
/// After a declined request, how long until the same member may ask again, ms: 7 days.
pub const DM_REQUEST_DECLINED_WAIT_MS: u64 = 7 * 24 * 60 * 60 * 1000;
/// Members one member may block from sending requests in a community (§8.15.1).
pub const DM_BLOCKS_MAX: usize = 1_000;

/// AutoMod rules per community (§8.17).
pub const AUTOMOD_RULES_MAX: usize = 10;
/// An AutoMod rule's `name`, scalars.
pub const AUTOMOD_RULE_NAME: (usize, usize) = (1, 100);
/// Keywords in one trigger (1 000), each 1–60 scalars.
pub const AUTOMOD_KEYWORDS_MAX: usize = 1_000;
/// One keyword or allow-list entry, scalars (its `*` wildcards included).
pub const AUTOMOD_KEYWORD: (usize, usize) = (1, 60);
/// Allow-list entries in one trigger.
pub const AUTOMOD_ALLOW_MAX: usize = 100;
/// Regular expressions in one trigger.
pub const AUTOMOD_REGEX_MAX: usize = 10;
/// One regular expression, scalars.
pub const AUTOMOD_REGEX: (usize, usize) = (1, 260);
/// Domains in a `links` trigger's `domains` or `allow`.
pub const AUTOMOD_DOMAINS_MAX: usize = 100;
/// One domain name, bytes (DNS).
pub const AUTOMOD_DOMAIN: (usize, usize) = (1, 253);
/// A `mention_spam` trigger's `max_mentions`: more unique mentions than this in one message
/// trigger it.
pub const AUTOMOD_MENTIONS: (u32, u32) = (1, 50);
/// A `block` action's custom `message`, scalars.
pub const AUTOMOD_BLOCK_MESSAGE_MAX: usize = 150;
/// A `timeout` action's `duration_s`: up to 28 days, as `member.timeout`.
pub const AUTOMOD_TIMEOUT_S: (u64, u64) = (1, 2_419_200);
/// Exempt roles of one rule.
pub const AUTOMOD_EXEMPT_ROLES_MAX: usize = 20;
/// Exempt channels (or categories) of one rule.
pub const AUTOMOD_EXEMPT_CHANNELS_MAX: usize = 50;
/// One rule's JSON, bytes: the 10 rules of `automod.rules.list` fit one frame.
pub const AUTOMOD_RULE_JSON_MAX: usize = 12_000;
/// The matched text an alert and an audit entry keep, scalars; never the whole message.
pub const AUTOMOD_MATCHED_MAX: usize = 100;

/// Whether `text` has between `min` and `max` Unicode scalar values and at most 4× `max` bytes.
#[must_use]
pub fn text_within(text: &str, (min, max): (usize, usize)) -> bool {
    if text.len() > max.saturating_mul(4) {
        return false;
    }
    let scalars = text.chars().count();
    (min..=max).contains(&scalars)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_counts_scalars() {
        assert!(text_within("ab", COMMUNITY_NAME));
        assert!(!text_within("a", COMMUNITY_NAME));
        assert!(text_within(&"é".repeat(32), DISPLAY_NAME));
        assert!(check_bio("Hi!\nI make *maps*.").is_ok());
        assert!(check_bio(&"é".repeat(BIO_MAX)).is_ok());
        assert!(check_bio(&"é".repeat(BIO_MAX + 1)).is_err());
        assert!(check_bio(" padded").is_err());
        assert!(check_bio("").is_err());
        assert!(check_bio("tab\there").is_err());
        assert!(check_bio("bidi\u{202E}x").is_err());
        assert!(check_bio(&format!("{}a", "a\n".repeat(BIO_LINES_MAX + 1))).is_err());
        assert!(check_bio(&format!("{}a", "a\n".repeat(BIO_LINES_MAX))).is_ok());
        assert!(!text_within(&"é".repeat(33), DISPLAY_NAME));
        assert!(!text_within("", MESSAGE_CONTENT));
    }

    // The window must hold the largest frame and leave half the 128-message queue free.
    const _: () = assert!(IN_FLIGHT_MIN as usize >= MAX_FRAGMENTS);
    const _: () = assert!(IN_FLIGHT_MAX <= 64);

    // The largest `voice.join` response fits in one frame: every participant of a full mesh,
    // the joiner included, with its base64 key package and member public key (plus about 400
    // bytes of fields each), and the ICE servers.
    const B64_PACKAGE: usize = VOICE_KEY_PACKAGE_MAX.div_ceil(3) * 4;
    const B64_MEMBER_KEY: usize = crate::keys::PUBLIC_KEY_LEN.div_ceil(3) * 4;
    const ICE_SERVER: usize = 3 * ICE_FIELD_MAX + 64;
    const _: () = assert!(
        VOICE_MESH_MAX as usize * (B64_PACKAGE + B64_MEMBER_KEY + 400)
            + ICE_SERVERS_MAX * ICE_SERVER
            + 1_024
            < MAX_FRAME
    );

    #[test]
    fn the_largest_voice_join_response_fits_in_one_frame() {
        use crate::command::object::{IcePolicy, IceServer, Opaque, VoiceParticipant};
        use crate::command::voice::Joined;
        use crate::envelope::ResponseEnvelope;
        use crate::ids::{ChannelId, MemberId, RequestId, VoiceSessionId};
        let key = crate::crypto::SecretKey::generate().unwrap().public_key();
        let participants = (0..VOICE_MESH_MAX)
            .map(|n| VoiceParticipant {
                member_id: MemberId::from_bytes([u8::try_from(n).unwrap(); 16]),
                voice_session: VoiceSessionId::from_bytes([u8::try_from(n).unwrap(); 16]),
                key_package: Some(Opaque(vec![0xff; VOICE_KEY_PACKAGE_MAX])),
                member_public_key: Some(key.clone()),
                self_mute: true,
                self_deaf: true,
                server_mute: true,
                server_deaf: true,
                can_speak: false,
                self_video: true,
                self_stream: true,
            })
            .collect();
        let field = |c: char| c.to_string().repeat(ICE_FIELD_MAX);
        let ice_servers = (0..ICE_SERVERS_MAX)
            .map(|_| IceServer {
                urls: vec![field('t')],
                username: Some(field('u')),
                credential: Some(field('c')),
            })
            .collect();
        let joined = Joined {
            channel_id: ChannelId::from_bytes([1; 16]),
            voice_session: VoiceSessionId::from_bytes([2; 16]),
            participants,
            ice_servers,
            ice_policy: IcePolicy::Relay,
            mesh_max: VOICE_MESH_MAX,
            bitrate: VOICE_BITRATE.1,
        };
        let response = ResponseEnvelope::ok_json(RequestId::random().unwrap(), &joined).unwrap();
        let bytes = serde_json::to_vec(&response).unwrap().len();
        let modelled = VOICE_MESH_MAX as usize * (B64_PACKAGE + B64_MEMBER_KEY + 400)
            + ICE_SERVERS_MAX * ICE_SERVER
            + 1_024;
        assert!(bytes <= modelled, "{bytes} bytes, modelled {modelled}");
        assert!(bytes < MAX_FRAME, "{bytes} bytes");
    }
    // A whole-mesh `voice.keys` (one sender-keys message, a wrapped key per other
    // participant) fits in one command envelope, so it never needs splitting.
    const B64_SENDER: usize = VOICE_SENDER_KEYS_MAX.div_ceil(3) * 4;
    const B64_WRAPPED: usize = VOICE_WRAPPED_KEY_MAX.div_ceil(3) * 4;
    const _: () = assert!(
        B64_SENDER + (VOICE_MESH_MAX as usize - 1) * (B64_WRAPPED + 64) + 1_024 < MAX_COMMAND
    );
    const _: () = assert!(IN_FLIGHT_MIN <= IN_FLIGHT_DEFAULT && IN_FLIGHT_DEFAULT <= IN_FLIGHT_MAX);
    // The largest sealed `voice.signal` fits in one command and its event in one frame.
    const B64_SIGNAL: usize = VOICE_SIGNAL_MAX.div_ceil(3) * 4;
    const _: () = assert!(VOICE_SIGNAL_MAX == 12_712);
    const _: () = assert!(B64_SIGNAL + 1_024 < MAX_COMMAND);
}
