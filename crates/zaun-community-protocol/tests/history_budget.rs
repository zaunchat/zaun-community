//! A `message.history` page always fits one frame (specification §8.5, §12): the largest
//! message the limits allow fits [`HISTORY_PAGE_BYTES`], and a response whose messages stay
//! within that budget fits [`MAX_FRAME`].
#![allow(clippy::unwrap_used, clippy::expect_used)]

use zaun_community_protocol::command::message::HistoryPage;
use zaun_community_protocol::command::object::{
    Attachment, Availability, Embed, Mentions, Message, ReactionCount, UploadFailure,
    message_json_len,
};
use zaun_community_protocol::envelope::ResponseEnvelope;
use zaun_community_protocol::ids::{AttachmentId, ChannelId, MemberId, MessageId, RequestId};
use zaun_community_protocol::limits::{
    ATTACHMENT_MIME_MAX, ATTACHMENT_NAME, ATTACHMENTS_PER_MESSAGE, EMOJI_MAX_BYTES,
    HISTORY_PAGE_BYTES, MAX_FRAME, MESSAGE_JSON_MAX, REACTIONS_PER_MESSAGE,
};

/// Embeds whose JSON, with empty content, is exactly [`MESSAGE_JSON_MAX`] bytes. A message's
/// content and embeds add exactly `message_json_len` bytes to its JSON (plus fixed keys), so
/// their shape does not matter, only that total.
/// The largest integer a JSON number carries (§2).
const JSON_SAFE_MAX: u64 = (1 << 53) - 1;

fn largest_embeds() -> Vec<Embed> {
    let mut embed = Embed {
        description: Some(String::new()),
        ..Embed::default()
    };
    let base = message_json_len("", std::slice::from_ref(&embed));
    embed.description = Some("a".repeat(MESSAGE_JSON_MAX - base));
    let embeds = vec![embed];
    assert_eq!(message_json_len("", &embeds), MESSAGE_JSON_MAX);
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
        failure: Some(UploadFailure::NotReceived),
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
        reply_to: Some(id),
        // History carries only `everyone` (member and role mentions travel in
        // `message.created`).
        mentions: Mentions {
            everyone: false,
            members: Vec::new(),
            roles: Vec::new(),
        },
        attachments: (0..ATTACHMENTS_PER_MESSAGE)
            .map(|n| largest_attachment(u8::try_from(n).unwrap()))
            .collect(),
        reactions: (0..REACTIONS_PER_MESSAGE).map(largest_reaction).collect(),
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
    assert!(
        message < HISTORY_PAGE_BYTES,
        "{message} > {HISTORY_PAGE_BYTES}"
    );
    // A response is its empty form plus each message and a comma; with the messages within
    // the budget it fits one frame.
    let empty = response(Vec::new());
    assert!(empty + HISTORY_PAGE_BYTES <= MAX_FRAME, "{empty}");
    assert!(response(vec![largest_message()]) <= MAX_FRAME);
    eprintln!("largest message {message} B, empty response {empty} B");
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
