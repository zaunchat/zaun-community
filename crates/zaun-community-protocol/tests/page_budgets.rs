//! Every paged response fits one frame (specification §12, [`PAGE_BYTES`]), computed from the
//! limits: the largest item each one can carry (a message, a message event, a report)
//! fits on its own, beside the largest rest of its response, and a response whose items
//! stay within the budget fits [`MAX_FRAME`]. The host always sends the first item and stops
//! before the budget is exceeded, so no response is ever too large to send.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::signed_fixtures as signed;

use serde_json::json;
use serde_json::value::RawValue;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::message::{HistoryPage, PinnedMessage, PinsPage};
use zaun_community_protocol::command::object::{
    Attachment, Availability, ChannelFloor, ChannelHead, Embed, Evidence, MediaHints, Mentions,
    Message, MessageKind, Outcome, ReactionCount, Report, ReportCategory, ReportStatus,
    ReportTarget, Resolution, Resync, Stream as SyncStream, UploadFailure, message_json_len,
};
use zaun_community_protocol::command::object::{
    Channel, ChannelPosition, Override, OverrideTarget, Retention,
};
use zaun_community_protocol::command::report::Page as ReportPage;
use zaun_community_protocol::command::sync::{ChannelEvents, EventsPage, Resumed};
use zaun_community_protocol::envelope::{EventEnvelope, ResponseEnvelope, Stream};
use zaun_community_protocol::event::{ChannelsReordered, DescriptorUpdated, MessagesBulkDeleted};
use zaun_community_protocol::event::{MessageCreated, MessageUpdated};
use zaun_community_protocol::expression::STICKERS_PER_MESSAGE;
use zaun_community_protocol::ids::ExpressionId;
use zaun_community_protocol::ids::{
    AttachmentId, ChannelId, CommunityId, MemberId, MessageId, ReportId, RequestId, RoleId,
};
use zaun_community_protocol::limits::{
    ATTACHMENT_MIME_MAX, ATTACHMENT_NAME, ATTACHMENTS_PER_MESSAGE, BULK_DELETE_MAX, CHANNEL_NAME,
    CHANNEL_TOPIC_MAX, CHANNELS_PER_COMMUNITY, EMOJI_MAX_BYTES, MAX_FRAME, MEDIA_DIMENSION_MAX,
    MEDIA_PREVIEW_MAX, MENTION_MEMBERS, MENTION_ROLES, MESSAGE_JSON_MAX, OVERRIDES_PER_CHANNEL,
    PAGE_BYTES, REACTIONS_PER_MESSAGE, REPORT_DESCRIPTION_MAX, REPORT_EVIDENCE_MAX,
    REPORT_NOTE_MAX, REPORT_SNAPSHOT_BYTES, RESUME_CHANNELS,
};
use zaun_community_protocol::model::{ChannelKind, DistributionMode, HistoryAccess};

/// The largest integer a JSON number carries (§2).
const JSON_SAFE_MAX: u64 = (1 << 53) - 1;

fn largest_embeds() -> Vec<Embed> {
    embeds_of(MESSAGE_JSON_MAX)
}

/// Embeds whose JSON, with empty content, is exactly `bytes`.
fn embeds_of(bytes: usize) -> Vec<Embed> {
    let mut embed = Embed {
        description: Some(String::new()),
        ..Embed::default()
    };
    let base = message_json_len("", std::slice::from_ref(&embed));
    embed.description = Some("a".repeat(bytes - base));
    let embeds = vec![embed];
    assert_eq!(message_json_len("", &embeds), bytes);
    embeds
}

/// Each string at its longest JSON form under its limit: a file name of 4-byte scalars (no
/// control character or backslash is allowed, and `"` takes only 2 bytes), a media type of
/// `"` (escaped to 2 bytes each; a real one is plainer), the longest numbers and enums.
fn largest_attachment(n: u8) -> Attachment {
    Attachment {
        attachment_id: AttachmentId::from_bytes([n; 16]),
        name: "😀".repeat(ATTACHMENT_NAME.1),
        size: u64::MAX,
        mime: "\"".repeat(ATTACHMENT_MIME_MAX),
        sha3_256: vec![0xff; 32],
        availability: Availability::Expired,
        expires_at: Some(u64::MAX),
        failure: Some(UploadFailure::NotReceived),
        media: MediaHints {
            width: Some(MEDIA_DIMENSION_MAX),
            height: Some(MEDIA_DIMENSION_MAX),
            duration_ms: Some(u32::MAX),
            preview: Some(vec![0xff; MEDIA_PREVIEW_MAX]),
        },
    }
}

/// An emoji of 64 bytes, all but one scalar `"` (escaped to 2 bytes).
fn largest_reaction(n: usize) -> ReactionCount {
    let mut emoji = "\"".repeat(EMOJI_MAX_BYTES - 2 - n.to_string().len());
    emoji.push_str(&n.to_string());
    emoji.push('é');
    assert_eq!(emoji.len(), EMOJI_MAX_BYTES);
    ReactionCount {
        emoji,
        count: u32::MAX,
        me: false,
    }
}

/// `@everyone`, 50 members and 20 roles: history and events carry what the host honoured.
fn largest_mentions() -> Mentions {
    Mentions {
        everyone: true,
        members: (0..MENTION_MEMBERS)
            .map(|n| MemberId::from_bytes([u8::try_from(n).unwrap(); 16]))
            .collect(),
        roles: (0..MENTION_ROLES)
            .map(|n| RoleId::from_bytes([u8::try_from(n).unwrap(); 16]))
            .collect(),
    }
}

fn largest_message() -> Message {
    let id = MessageId::from_bytes([7; 16]);
    Message {
        message_id: id,
        channel_id: ChannelId::from_bytes([7; 16]),
        sequence: JSON_SAFE_MAX,
        author_id: MemberId::from_bytes([7; 16]),
        created_at: JSON_SAFE_MAX,
        edited_at: Some(JSON_SAFE_MAX),
        content: String::new(),
        embeds: largest_embeds(),
        components: Vec::new(),
        flags: 0,
        interaction_metadata: None,
        reply_to: Some(id),
        mentions: largest_mentions(),
        attachments: (0..ATTACHMENTS_PER_MESSAGE)
            .map(|n| largest_attachment(u8::try_from(n).unwrap()))
            .collect(),
        sticker_ids: (0..STICKERS_PER_MESSAGE)
            .map(|n| ExpressionId::from_bytes([u8::try_from(n).unwrap(); 16]))
            .collect(),
        reactions: (0..REACTIONS_PER_MESSAGE).map(largest_reaction).collect(),
        // A message is never both a pin notice and full of embeds; each field at its largest.
        kind: MessageKind::Pin,
        reference: Some(id),
        pinned: true,
        sealed: None,
    }
}

fn response(messages: Vec<Message>) -> usize {
    let page = HistoryPage {
        messages,
        has_more: true,
        floor: JSON_SAFE_MAX,
    };
    let env = ResponseEnvelope::ok_json(RequestId::from_bytes([9; 16]), &page).unwrap();
    serde_json::to_string(&env).unwrap().len()
}

#[test]
fn the_largest_message_fits_a_page_and_a_full_page_fits_a_frame() {
    let message = serde_json::to_string(&largest_message()).unwrap().len();
    // One message plus its separating comma is within the page budget, with room to spare.
    assert!(message < PAGE_BYTES, "{message} > {PAGE_BYTES}");
    // A response is its empty form plus each message and a comma; with the messages within
    // the budget it fits one frame.
    let empty = response(Vec::new());
    assert!(empty + PAGE_BYTES <= MAX_FRAME, "{empty}");
    assert!(response(vec![largest_message()]) <= MAX_FRAME);
    eprintln!("largest message {message} B, empty response {empty} B");
}

#[test]
fn the_largest_pin_fits_a_page_and_a_full_pins_page_fits_a_frame() {
    let pin = PinnedMessage {
        pinned_at: JSON_SAFE_MAX,
        pinned_by: MemberId::from_bytes([8; 16]),
        message: largest_message(),
    };
    let one = serde_json::to_string(&pin).unwrap().len();
    assert!(one < PAGE_BYTES, "{one} > {PAGE_BYTES}");
    let page = |pins| {
        let page = PinsPage {
            pins,
            has_more: true,
        };
        let env = ResponseEnvelope::ok_json(RequestId::from_bytes([9; 16]), &page).unwrap();
        serde_json::to_string(&env).unwrap().len()
    };
    assert!(page(Vec::new()) + PAGE_BYTES <= MAX_FRAME);
    assert!(page(vec![pin]) <= MAX_FRAME);
}

#[test]
fn rewriting_a_command_never_grows_its_embeds() {
    // Whitespace, null fields, `"inline": false`, an empty field list and non-minimal escapes
    // all shrink or vanish when the host writes the embeds back.
    let sent = r#"[ { "title" : "Ab", "description": null, "fields": [],
        "author": {"name": "é", "url": null}, "color": 5 },
        {"fields": [{"name": "n", "value": "v", "inline": false}]} ]"#;
    let embeds: Vec<Embed> = serde_json::from_str(sent).unwrap();
    let written = serde_json::to_string(&embeds).unwrap();
    assert!(written.len() < sent.len(), "{written}");
    assert_eq!(
        written,
        r#"[{"title":"Ab","color":5,"author":{"name":"é"}},{"fields":[{"name":"n","value":"v"}]}]"#
    );
}

/// Text of `n` scalars at its longest JSON form: control characters, 6 bytes each.
fn widest(n: usize) -> String {
    "\u{1}".repeat(n)
}

fn envelope(
    kind: &str,
    stream: Stream,
    channel: bool,
    body: &impl serde::Serialize,
) -> Box<RawValue> {
    let env = EventEnvelope {
        v: 1,
        kind: kind.into(),
        community_id: CommunityId::from_bytes([0xff; 32]),
        channel_id: channel.then(|| ChannelId::from_bytes([1; 16])),
        stream,
        sequence: Some(JSON_SAFE_MAX),
        timestamp: JSON_SAFE_MAX,
        actor_id: Some(MemberId::from_bytes([1; 16])),
        body: serde_json::value::to_raw_value(body).unwrap(),
    };
    serde_json::value::to_raw_value(&env).unwrap()
}

/// `message.created` with every field at its largest.
fn largest_created() -> Box<RawValue> {
    let id = MessageId::from_bytes([3; 16]);
    let body = MessageCreated {
        message_id: id,
        author_id: MemberId::from_bytes([3; 16]),
        content: String::new(),
        embeds: largest_embeds(),
        components: Vec::new(),
        flags: 0,
        interaction_metadata: None,
        reply_to: Some(id),
        mentions: largest_mentions(),
        attachments: (0..ATTACHMENTS_PER_MESSAGE)
            .map(|n| largest_attachment(u8::try_from(n).unwrap()))
            .collect(),
        sticker_ids: (0..STICKERS_PER_MESSAGE)
            .map(|n| ExpressionId::from_bytes([u8::try_from(n).unwrap(); 16]))
            .collect(),
        kind: MessageKind::Pin,
        reference: Some(id),
        sealed: None,
    };
    envelope("message.created", Stream::Channel, true, &body)
}

/// `message.updated` with every field at its largest.
fn largest_updated() -> Box<RawValue> {
    let body = MessageUpdated {
        message_id: MessageId::from_bytes([3; 16]),
        content: String::new(),
        embeds: Some(largest_embeds()),
        components: None,
        flags: None,
        mentions: Some(largest_mentions()),
        edited_at: JSON_SAFE_MAX,
        sealed: None,
    };
    envelope("message.updated", Stream::Channel, true, &body)
}

/// A report as the host renders it, above its largest: 20 evidence items, each with every
/// key (snapshot, `omitted` and `redacted` at once, which never happens), whose snapshots
/// total [`REPORT_SNAPSHOT_BYTES`]; the longest description, note and enums.
fn largest_report() -> Report {
    let one = embeds_of(64);
    let rest = (REPORT_EVIDENCE_MAX - 1) * message_json_len("", &one);
    let evidence = (0..REPORT_EVIDENCE_MAX)
        .map(|n| Evidence {
            channel_id: ChannelId::from_bytes([u8::try_from(n).unwrap(); 16]),
            message_id: MessageId::from_bytes([u8::try_from(n).unwrap(); 16]),
            content_snapshot: Some(String::new()),
            embeds_snapshot: if n == 0 {
                embeds_of(REPORT_SNAPSHOT_BYTES - rest)
            } else {
                one.clone()
            },
            omitted: true,
            redacted: true,
        })
        .collect::<Vec<_>>();
    let total: usize = evidence
        .iter()
        .map(|e| message_json_len("", &e.embeds_snapshot))
        .sum();
    assert_eq!(total, REPORT_SNAPSHOT_BYTES);
    Report {
        report_id: ReportId::from_bytes([5; 16]),
        category: ReportCategory::Exploitation,
        description: Some(widest(REPORT_DESCRIPTION_MAX)),
        target: ReportTarget::Message(MessageId::from_bytes([5; 16])),
        evidence,
        evidence_next: Some(u32::MAX),
        reporter_id: Some(MemberId::from_bytes([5; 16])),
        status: ReportStatus::Reviewing,
        resolution: Some(Resolution {
            outcome: Outcome::ActionTaken,
            note: Some(widest(REPORT_NOTE_MAX)),
            actor_id: MemberId::from_bytes([6; 16]),
            at: JSON_SAFE_MAX,
        }),
        created_at: JSON_SAFE_MAX,
    }
}

fn largest_report_event() -> Box<RawValue> {
    envelope("report.updated", Stream::Member, false, &largest_report())
}

/// `community.descriptor_updated` with the largest descriptor (§4.1: every text at its
/// byte ceiling, one rotation, every list full) and delegation (four 2 048-byte addresses).
fn largest_descriptor_event() -> Box<RawValue> {
    use signed::{HOST, MEMBER, ROOT0, ROOT1, key, rotation, sign_rotation};
    use zaun_community_protocol::signed::{DelegationRef, SignedObject};
    let wide = |scalars: usize| "😀".repeat(scalars);
    let mut delegation = signed::delegation(signed::genesis_community(), u64::MAX >> 11);
    delegation.host_addresses = vec!["a".repeat(2_048); 4];
    let mut d = signed::descriptor(ROOT1, JSON_SAFE_MAX, Vec::new(), Some(&delegation));
    d.rotations = vec![sign_rotation(&rotation(1, ROOT0, ROOT1), ROOT1)];
    d.name = wide(100);
    d.description = Some(wide(1_000));
    d.languages = vec!["a".repeat(35); 8];
    d.categories = vec![wide(32); 8];
    // The rules field is at most 8 192 bytes with its prefixes: 4 + 5 × 4 + 4 × 2 000 + 168.
    d.rules = vec![wide(500), wide(500), wide(500), wide(500), wide(42)];
    d.moderation_policy = Some(wide(4_000));
    d.operator_contact = Some(wide(256));
    d.abuse_contact = Some(wide(256));
    d.public_channel_links = vec!["a".repeat(2_048); 4];
    d.delegation = Some(DelegationRef {
        epoch: delegation.epoch,
        delegation_hash: [0; 32],
    });
    let _ = (HOST, MEMBER);
    let body = DescriptorUpdated {
        descriptor: d.sign_deterministic(&key(ROOT1)).unwrap().to_json(),
        delegation: delegation
            .sign_deterministic(&key(ROOT1))
            .unwrap()
            .to_json(),
    };
    envelope("community.descriptor_updated", Stream::Member, false, &body)
}

/// `messages.bulk_deleted` with 1 000 ids, `channel.reordered` with every channel, and a
/// channel object with 100 overrides and the longest name and topic.
fn largest_lists() -> Vec<(&'static str, Box<RawValue>)> {
    let ids = |n: usize| {
        let mut b = [7; 16];
        b[0] = u8::try_from(n % 256).unwrap();
        b[1] = u8::try_from(n / 256).unwrap();
        b
    };
    let bulk = MessagesBulkDeleted {
        message_ids: (0..BULK_DELETE_MAX)
            .map(|n| MessageId::from_bytes(ids(n)))
            .collect(),
    };
    let reordered = ChannelsReordered {
        positions: (0..CHANNELS_PER_COMMUNITY)
            .map(|n| ChannelPosition {
                channel_id: ChannelId::from_bytes(ids(n)),
                position: u32::MAX,
                parent_id: Some(ChannelId::from_bytes(ids(n))),
            })
            .collect(),
    };
    let mut config = serde_json::Map::new();
    config.insert("user_limit".into(), json!(99));
    let channel = Channel {
        channel_id: ChannelId::from_bytes([1; 16]),
        kind: ChannelKind::Announcement,
        name: widest(CHANNEL_NAME.1),
        topic: Some(widest(CHANNEL_TOPIC_MAX)),
        parent_id: Some(ChannelId::from_bytes([2; 16])),
        position: u32::MAX,
        slowmode_s: u32::MAX,
        locked: false,
        typing: zaun_community_protocol::model::TypingMode::Anonymous,
        retention: Retention {
            max_age_s: Some(JSON_SAFE_MAX),
            max_count: Some(JSON_SAFE_MAX),
        },
        sync_with_parent: false,
        history: HistoryAccess::SinceJoined,
        history_rev: JSON_SAFE_MAX,
        distribution: DistributionMode::NativePublicChannel,
        overrides: (0..OVERRIDES_PER_CHANNEL)
            .map(|n| Override {
                target: OverrideTarget::Member(MemberId::from_bytes(ids(n))),
                allow: Permissions::KNOWN,
                deny: Permissions::KNOWN,
            })
            .collect(),
        config,
        head_seq: Some(JSON_SAFE_MAX),
        user_limit: Some(u32::MAX),
        bitrate: Some(u32::MAX),
        voice_participants: None,
        participants: Vec::new(),
        encrypted: false,
    };
    vec![
        (
            "messages.bulk_deleted",
            envelope("messages.bulk_deleted", Stream::Channel, true, &bulk),
        ),
        (
            "channel.reordered",
            envelope("channel.reordered", Stream::Member, false, &reordered),
        ),
        (
            "channel.updated",
            envelope("channel.updated", Stream::Member, true, &channel),
        ),
    ]
}

/// The largest events: those carrying messages, reports, the descriptor or long lists. The
/// others are small fixed objects (members, roles, reactions, signals).
fn largest_events() -> Vec<(&'static str, Box<RawValue>)> {
    let mut events = vec![
        ("message.created", largest_created()),
        ("message.updated", largest_updated()),
        ("report.updated", largest_report_event()),
        ("community.descriptor_updated", largest_descriptor_event()),
    ];
    events.extend(largest_lists());
    events
}

fn respond(body: &impl serde::Serialize) -> usize {
    let env = ResponseEnvelope::ok_json(RequestId::from_bytes([9; 16]), body).unwrap();
    serde_json::to_string(&env).unwrap().len()
}

fn events_page(events: Vec<Box<RawValue>>) -> EventsPage {
    EventsPage {
        events,
        has_more: true,
        floor: Some(JSON_SAFE_MAX),
    }
}

/// `sync.resume` with everything but events above its largest: 100 listed channels each with
/// a floor, a (trimmed) channel entry, a resync entry and a hidden entry (a real listed
/// channel has one of these), the other 400 channels `new`, and `events` in the member page.
fn largest_resume(events: Vec<Box<RawValue>>) -> Resumed {
    let id = |n: usize| {
        ChannelId::from_bytes([
            u8::try_from(n % 256).unwrap(),
            7,
            7,
            7,
            7,
            7,
            7,
            7,
            7,
            7,
            7,
            7,
            7,
            7,
            7,
            u8::try_from(n / 256).unwrap(),
        ])
    };
    Resumed {
        member: Some(events_page(events)),
        channels: (0..RESUME_CHANNELS)
            .map(|n| ChannelEvents {
                channel_id: id(n),
                events: Vec::new(),
                has_more: true,
            })
            .collect(),
        resync: std::iter::once(Resync {
            stream: SyncStream::Member,
            channel_id: None,
        })
        .chain((0..RESUME_CHANNELS).map(|n| Resync {
            stream: SyncStream::Channel,
            channel_id: Some(id(n)),
        }))
        .collect(),
        hidden: (0..RESUME_CHANNELS).map(id).collect(),
        new: (RESUME_CHANNELS..CHANNELS_PER_COMMUNITY)
            .map(|n| ChannelHead {
                channel_id: id(n),
                head_seq: JSON_SAFE_MAX,
                floor: JSON_SAFE_MAX,
            })
            .collect(),
        floors: (0..RESUME_CHANNELS)
            .map(|n| ChannelFloor {
                channel_id: id(n),
                floor: JSON_SAFE_MAX,
            })
            .collect(),
        chain_heads: Vec::new(),
    }
}

#[test]
fn the_largest_event_fits_a_sync_events_page() {
    // A `sync.events` page with its items within `PAGE_BYTES` fits a frame, and so does one
    // holding only the largest event of each kind (the host always sends the first).
    let empty = respond(&events_page(Vec::new()));
    assert!(empty + PAGE_BYTES <= MAX_FRAME, "{empty}");
    for (kind, event) in largest_events() {
        let size = event.get().len();
        assert!(size < PAGE_BYTES, "{kind}: {size}");
        let page = respond(&events_page(vec![event]));
        assert!(page <= MAX_FRAME, "{kind}: {page}");
        eprintln!("{kind}: {size} B, alone in a page {page} B");
    }
}

#[test]
fn a_resume_without_events_fits_and_its_events_go_only_within_the_budget() {
    // `sync.resume` forces no event in: the rest of the response must fit on its own, and
    // events join only within `PAGE_BYTES`; a stream cut short continues with `sync.events`.
    let rest = respond(&largest_resume(Vec::new()));
    assert!(rest < PAGE_BYTES, "{rest}");
    for (kind, event) in largest_events() {
        let with = respond(&largest_resume(vec![event]));
        eprintln!("{kind} beside the largest resume rest: {with} B (rest {rest} B)");
    }
}

#[test]
fn the_largest_report_fits_a_get_and_a_list_page() {
    let report = largest_report();
    let get = respond(&report);
    assert!(get <= MAX_FRAME, "{get}");
    let one = serde_json::to_string(&report).unwrap().len();
    assert!(one < PAGE_BYTES);
    let empty = respond(&ReportPage {
        reports: Vec::new(),
        next: Some(ReportId::from_bytes([5; 16])),
    });
    assert!(empty + PAGE_BYTES <= MAX_FRAME, "{empty}");
    eprintln!("largest report {one} B, report.get {get} B");
}

#[test]
fn a_full_reaction_list_page_is_far_below_the_byte_budget() {
    use zaun_community_protocol::command::message::ReactionMembers;
    let id = MemberId::from_bytes([8; 16]);
    let page = ReactionMembers {
        member_ids: vec![id; zaun_community_protocol::limits::PAGE_SMALL],
        next: Some(id),
    };
    let len = serde_json::to_string(&page).unwrap().len();
    assert!(len * 4 < PAGE_BYTES, "{len}");
}
