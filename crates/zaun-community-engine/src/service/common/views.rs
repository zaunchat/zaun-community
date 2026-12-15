//! Wire objects (specification §8) built from stored rows.

use rusqlite::Connection;
use zaun_community_protocol::command::object as wire;
use zaun_community_protocol::command::object::{
    Channel, CommunityProfile, Member, Message, ReactionCount, Retention, ReviewFailure, Role,
};
use zaun_community_protocol::ids::DescriptorHash;
use zaun_community_protocol::json::SignedJson;
use zaun_community_protocol::model::{ChannelKind, DistributionMode};
use zaun_community_protocol::permissions::{Override, OverrideTarget};

use crate::prelude::*;
use crate::repo::communities::CommunityRecord;
use crate::repo::members::{MemberRecord, roles as member_roles};
use crate::repo::messages;
use crate::repo::messages::MessageRecord;
use crate::repo::roles::RoleRecord;

/// A wire override from a stored one.
#[must_use]
pub fn wire_override(o: &Override) -> wire::Override {
    wire::Override {
        target: match o.target {
            OverrideTarget::Role(r) => wire::OverrideTarget::Role(r),
            OverrideTarget::Member(m) => wire::OverrideTarget::Member(m),
        },
        allow: o.allow,
        deny: o.deny,
    }
}

/// A stored override from a wire one.
#[must_use]
pub fn stored_override(o: &wire::Override) -> Override {
    Override {
        target: match o.target {
            wire::OverrideTarget::Role(r) => OverrideTarget::Role(r),
            wire::OverrideTarget::Member(m) => OverrideTarget::Member(m),
        },
        allow: o.allow,
        deny: o.deny,
    }
}

/// The channel object; `head` is included for `sync.snapshot` (§10.1).
#[must_use]
pub fn channel(view: &ChannelView, head: Option<u64>) -> Channel {
    let r = &view.rec;
    Channel {
        channel_id: r.channel_id,
        // A DM is stored as a text channel and marked by its participants (§8.15).
        kind: if view.dm.is_some() {
            ChannelKind::Dm
        } else {
            r.kind
        },
        name: r.name.clone(),
        topic: r.topic.clone(),
        parent_id: r.parent_id,
        position: r.position,
        slowmode_s: r.slowmode_s,
        locked: r.locked,
        typing: r.typing,
        retention: Retention {
            max_age_s: r.retention_s,
            max_count: r.retention_count,
        },
        sync_with_parent: r.sync_with_parent,
        history: r.history,
        history_rev: r.history_rev,
        distribution: DistributionMode::DirectSimplex,
        overrides: view.overrides.iter().map(wire_override).collect(),
        config: serde_json::Map::new(),
        head_seq: head,
        user_limit: r.user_limit,
        bitrate: r.voice_bitrate(),
        voice_participants: None,
        participants: view.dm.map(Vec::from).unwrap_or_default(),
        encrypted: r.encrypted,
    }
}

/// The role object.
#[must_use]
pub fn role(r: &RoleRecord) -> Role {
    Role {
        role_id: r.role_id,
        name: r.name.clone(),
        color: r.color,
        hoist: r.hoist,
        mentionable: r.mentionable,
        position: u32::try_from(r.position).unwrap_or(0),
        permissions: r.permissions,
        managed_by: r.managed_by,
    }
}

/// The member object; `own` adds the fields only the member itself sees (§8.3).
///
/// # Errors
/// SQLite errors.
pub fn member(
    conn: &Connection,
    c: CommunityId,
    r: &MemberRecord,
    own: bool,
) -> rusqlite::Result<Member> {
    let (status_text, status_emoji, status_expires_at) =
        crate::service::presence::timers::fields(conn, c, r.member_id)?;
    Ok(Member {
        member_id: r.member_id,
        display_name: r.nickname.clone().unwrap_or_default(),
        role_ids: member_roles::list(conn, c, r.member_id)?,
        joined_at: r.joined_at.unwrap_or(r.requested_at),
        timeout_until: if own { r.timeout_until } else { None },
        state: own.then_some(r.state),
        admission: None,
        note: None,
        bot_id: r.bot_id,
        status_text,
        status_emoji,
        status_expires_at,
        avatar: crate::repo::members::avatar::get(conn, c, r.member_id)?,
        bio: crate::repo::members::profile::bio(conn, c, r.member_id)?,
        banner: crate::repo::members::profile::banner(conn, c, r.member_id)?,
        banner_focus: crate::repo::members::profile::banner_focus(conn, c, r.member_id)?,
        voice_channel_id: None,
    })
}

/// For a bot `viewer`, fills `m.voice_channel_id`: the voice channel `m` is connected to,
/// when the bot can see it. Nothing for anyone else.
///
/// # Errors
/// SQLite errors.
pub fn with_voice(
    conn: &Connection,
    c: CommunityId,
    viewer: &Actor,
    m: &mut Member,
    now: u64,
) -> rusqlite::Result<()> {
    if viewer.member.bot_id.is_none() {
        return Ok(());
    }
    let Some(stay) = crate::repo::voice::get(conn, c, m.member_id)? else {
        return Ok(());
    };
    if ChannelView::load(conn, c, stay.channel)?.is_some_and(|v| v.visible_to(viewer, now)) {
        m.voice_channel_id = Some(stay.channel);
    }
    Ok(())
}

/// The host-managed profile stored in `communities.settings`, without the pictures (see
/// [`profile_with_pictures`]).
#[must_use]
pub fn profile(rec: &CommunityRecord) -> CommunityProfile {
    let mut p = serde_json::from_str(&rec.settings).unwrap_or(CommunityProfile {
        system_channel_id: None,
        default_slowmode_s: 0,
        review_failure: ReviewFailure::Open,
        icon: None,
        banner: None,
        banner_focus: None,
    });
    // The pictures live in `community_pictures`, never in the settings.
    p.icon = None;
    p.banner = None;
    p.banner_focus = None;
    p
}

/// The host-managed profile as members see it: [`profile`] with the community's icon and
/// banner (§8.1 "Community pictures").
///
/// # Errors
/// SQLite errors.
pub fn profile_with_pictures(
    conn: &Connection,
    c: CommunityId,
    rec: &CommunityRecord,
) -> rusqlite::Result<CommunityProfile> {
    use zaun_community_protocol::command::community::PictureSlot;
    Ok(CommunityProfile {
        icon: crate::repo::communities::pictures::get(conn, c, PictureSlot::Icon)?,
        banner: crate::repo::communities::pictures::get(conn, c, PictureSlot::Banner)?,
        banner_focus: crate::repo::communities::pictures::banner_focus(conn, c)?,
        ..profile(rec)
    })
}

/// The stored signed descriptor and delegation.
#[must_use]
pub fn signed_pair(rec: &CommunityRecord) -> (SignedJson, SignedJson) {
    (
        SignedJson {
            bytes: rec.descriptor.clone(),
            sig: rec.descriptor_sig.clone(),
        },
        SignedJson {
            bytes: rec.delegation.clone(),
            sig: rec.delegation_sig.clone(),
        },
    )
}

/// The stored pair, or nothing when the session's client holds it already (§6.2).
#[must_use]
pub fn pair_unless_held(
    rec: &CommunityRecord,
    held: Option<DescriptorHash>,
) -> (Option<SignedJson>, Option<SignedJson>) {
    if held == Some(descriptor_hash(rec)) {
        return (None, None);
    }
    let (d, g) = signed_pair(rec);
    (Some(d), Some(g))
}

/// `SHA3-256` of the stored descriptor's bytes.
#[must_use]
pub fn descriptor_hash(rec: &CommunityRecord) -> DescriptorHash {
    DescriptorHash::from_bytes(zaun_community_protocol::crypto::content_hash(
        &rec.descriptor,
    ))
}

/// The message object as seen by `viewer`, with the mentions the host honoured.
///
/// # Errors
/// SQLite errors.
pub fn message(
    conn: &Connection,
    c: CommunityId,
    r: &MessageRecord,
    viewer: MemberId,
) -> rusqlite::Result<Message> {
    let reactions = messages::reactions(conn, c, r.message_id, viewer)?
        .into_iter()
        .map(|(emoji, count, me)| ReactionCount { emoji, count, me })
        .collect();
    Ok(Message {
        message_id: r.message_id,
        channel_id: r.channel_id,
        sequence: r.created_seq,
        author_id: r.author,
        created_at: r.created_at,
        edited_at: r.edited_at,
        content: r.content.clone().unwrap_or_default(),
        embeds: r.embeds.clone(),
        components: r.components.clone(),
        flags: r.wire_flags,
        interaction_metadata: r.interaction_metadata.clone(),
        reply_to: r.reply_to,
        mentions: r.mentions.clone(),
        attachments: crate::repo::attachments::of_message(conn, c, r.message_id)?
            .iter()
            .map(crate::repo::attachments::AttachmentRecord::object)
            .collect(),
        sticker_ids: crate::repo::expressions::stickers::of(conn, c, r.message_id)?,
        reactions,
        kind: r.kind,
        reference: r.reference,
        pinned: crate::repo::pins::is_pinned(conn, c, r.message_id)?,
        sealed: r
            .sealed
            .as_ref()
            .map(|(s, _)| zaun_community_protocol::command::object::Opaque(s.clone())),
    })
}
