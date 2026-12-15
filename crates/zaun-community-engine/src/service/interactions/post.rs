//! Posting a channel message: shared by `message.send` and bots' interaction replies, so both
//! store and announce messages the same way (§8.5, §8.14).

use zaun_community_protocol::command::object::{
    Component, Embed, InteractionMetadata, Mentions, MessageKind, Opaque, assign_ids,
    component_attachments,
};
use zaun_community_protocol::event::MessageCreated;
use zaun_community_protocol::ids::MessageId;

use crate::prelude::*;
use crate::repo::attachments::{AttachmentRecord, State};
use crate::repo::messages::MessageRecord;
use crate::repo::{attachments, messages};
use crate::transport::{Control, FileRef};

/// A message to post, already checked.
#[derive(Debug)]
pub(crate) struct Post {
    /// The id it takes; `None` draws a new one. A reviewed post keeps the id its review bots
    /// saw (§8.13 "Review").
    pub id: Option<MessageId>,
    pub content: String,
    pub embeds: Vec<Embed>,
    pub components: Vec<Component>,
    pub wire_flags: u32,
    pub metadata: Option<Box<InteractionMetadata>>,
    pub reply_to: Option<MessageId>,
    /// As honoured by the host.
    pub mentions: Mentions,
    pub files: Vec<AttachmentRecord>,
    /// Stickers of the community (§8.16), checked.
    pub stickers: Vec<zaun_community_protocol::ids::ExpressionId>,
    /// A system message's kind and the message it is about (§8.5); `Default` and `None`
    /// for what a member or bot writes.
    pub kind: MessageKind,
    pub reference: Option<MessageId>,
    /// Encrypted channels (ADR-0023): the sealed body and its epoch, checked.
    pub sealed: Option<(Opaque, u64)>,
}

/// Emits `message.created`, stores the message and attaches its files; returns its id and
/// sequence.
///
/// # Errors
/// SQLite and serialisation errors.
pub(crate) fn post(
    ctx: &mut Ctx<'_>,
    author: &Actor,
    view: &ChannelView,
    mut p: Post,
) -> Result<(MessageId, u64), ServiceError> {
    // In an encrypted channel (§8.18) only members can write, sealed: an interaction reply
    // or any other host-made text would be readable by the host. System messages ("pinned
    // a message") carry no text.
    if view.rec.encrypted && p.sealed.is_none() && p.kind.is_default() {
        return Err(ErrorBody::bad_request(Some("sealed")).into());
    }
    // Components without an `id` get one (§8.14).
    assign_ids(&mut p.components);
    let message_id = match p.id {
        Some(id) => id,
        None => ctx.new_id(MessageId::random)?,
    };
    let ch = view.id();
    let event = Event::MessageCreated(MessageCreated {
        message_id,
        author_id: author.id(),
        content: p.content.clone(),
        embeds: p.embeds.clone(),
        components: p.components.clone(),
        flags: p.wire_flags,
        interaction_metadata: p.metadata.clone(),
        reply_to: p.reply_to,
        mentions: p.mentions.clone(),
        attachments: p.files.iter().map(AttachmentRecord::object).collect(),
        sticker_ids: p.stickers.clone(),
        kind: p.kind,
        reference: p.reference,
        sealed: p.sealed.as_ref().map(|(s, _)| s.clone()),
    });
    let sequence = ctx.emit_channel(ch, &event)?;
    let rec = MessageRecord {
        message_id,
        channel_id: ch,
        created_seq: sequence,
        author: author.id(),
        content: Some(p.content),
        reply_to: p.reply_to,
        // `insert` sets the `@everyone` bit from `mentions`.
        flags: 0,
        policy_rev: view.rec.history_rev,
        created_at: ctx.now_ms,
        edited_at: None,
        embeds: p.embeds,
        wire_flags: p.wire_flags,
        components: p.components,
        interaction_metadata: p.metadata,
        mentions: p.mentions,
        kind: p.kind,
        reference: p.reference,
        sealed: p.sealed.map(|(s, e)| (s.0, e)),
    };
    messages::insert(ctx.tx, author.community, &rec)?;
    crate::repo::expressions::stickers::set(ctx.tx, author.community, message_id, &p.stickers)?;
    for (position, file) in p.files.iter().enumerate() {
        attachments::attach(ctx.tx, author.community, file.id, message_id, position)?;
        // Readers open a posted file within seconds (pictures show inline): a kept file's
        // upload to the file servers starts now rather than with the first
        // `attachment.download`. A relay-only file is there already.
        if file.state == State::Stored {
            ctx.changes.controls.push(Control::PrepareFile(FileRef {
                community: author.community,
                attachment: file.id,
            }));
        }
    }
    Ok((message_id, sequence))
}

/// Every picture or file a component shows is one of `files`, and thumbnails and gallery
/// pictures are images a client can show without loading anything else (not SVG).
///
/// # Errors
/// `BAD_REQUEST` naming the component field.
pub(crate) fn component_files(
    components: &[Component],
    files: &[AttachmentRecord],
) -> Result<(), ServiceError> {
    for (field, id) in component_attachments(components) {
        let Some(file) = files.iter().find(|f| f.id == id) else {
            return Err(ErrorBody::bad_request(Some(field)).into());
        };
        let mime = file.mime.to_ascii_lowercase();
        let image = mime.starts_with("image/") && !mime.starts_with("image/svg");
        if field != "components.file" && !image {
            return Err(ErrorBody::bad_request(Some(field)).into());
        }
    }
    Ok(())
}
