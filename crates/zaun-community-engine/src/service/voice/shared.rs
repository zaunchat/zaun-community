//! What the voice handlers share: the configuration, access checks, the participant object and the
//! events about a stay.

use rusqlite::Connection;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::command::object::{BotKind, Opaque, VoiceParticipant};
use zaun_community_protocol::event::{VoiceLeft, VoiceLeftReason, VoiceUpdated};
use zaun_community_protocol::keys::PublicKey;
use zaun_community_protocol::model::ChannelKind;

use crate::VoiceConfig;
use crate::prelude::*;
use crate::repo::voice;
use crate::repo::voice::ParticipantRecord;
use crate::service::{LiveEvent, event_envelope};

pub(crate) fn config(ctx: &Ctx<'_>) -> Result<VoiceConfig, ServiceError> {
    ctx.host
        .voice
        .clone()
        .ok_or_else(|| ErrorBody::unsupported_feature("voice").into())
}

pub(crate) fn not_in_voice() -> ServiceError {
    ErrorBody::conflict(Reason::InvalidState).into()
}

/// What a member may do in a voice channel it may stay in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Media {
    /// `SPEAK`.
    pub(crate) speak: bool,
    /// `STREAM`: camera video and screen share.
    pub(crate) stream: bool,
}

/// Whether `a` may stay in voice channel `view`: it can view it and holds `CONNECT` (a timeout
/// or a `restrict_voice` lockdown removes it). Also answers `SPEAK` and `STREAM`.
pub(crate) fn access(a: &Actor, view: &ChannelView, now: u64) -> Option<Media> {
    if !a.state().is_admitted() || view.rec.kind != ChannelKind::Voice || !view.visible_to(a, now) {
        return None;
    }
    let p = a.resolver(now).channel(&view.input()).effective;
    p.contains(P::CONNECT).then(|| Media {
        speak: p.contains(P::SPEAK),
        stream: p.contains(P::STREAM),
    })
}

/// What voice may do with `m`, when it is a bot: `None` for a member.
pub(crate) struct BotVoice {
    /// It holds the `voice` capability (ADR-0020); without it a bot never stays in voice.
    pub(crate) granted: bool,
    /// The host runs it: it is always deafened, so members wrap it none of their media keys
    /// and the host never holds them.
    pub(crate) hosted: bool,
}

pub(crate) fn bot_voice(
    tx: &Connection,
    c: CommunityId,
    m: MemberId,
    policy: Option<&crate::bot_policy::BotPolicy>,
) -> Result<Option<BotVoice>, ServiceError> {
    Ok(crate::repo::bots::of_member(tx, c, m)?.map(|b| BotVoice {
        granted: crate::bot_policy::effective(policy, &b.grants)
            .capabilities
            .voice,
        hosted: b.kind == BotKind::Hosted,
    }))
}

/// [`access`], and for a bot its `voice` grant too: a bot whose grant is gone may not stay.
pub(crate) fn may_stay(
    tx: &Connection,
    a: &Actor,
    view: &ChannelView,
    now: u64,
) -> Result<Option<Media>, ServiceError> {
    if bot_voice(tx, a.community, a.id(), None)?.is_some_and(|b| !b.granted) {
        return Ok(None);
    }
    Ok(access(a, view, now))
}

/// The wire participant of a stay; `with_key` adds its key package.
pub(crate) fn participant(
    tx: &Connection,
    c: CommunityId,
    rec: &ParticipantRecord,
    with_key: bool,
) -> Result<VoiceParticipant, ServiceError> {
    let (server_mute, server_deaf) = voice::moderation(tx, c, rec.member)?;
    let member_public_key = if with_key {
        let key = crate::repo::members::key(tx, c, rec.member)?
            .ok_or_else(|| ServiceError::Internal("a participant without a member row".into()))?;
        Some(
            PublicKey::from_bytes(&key)
                .map_err(|e| ServiceError::Internal(format!("stored member key: {e}")))?,
        )
    } else {
        None
    };
    Ok(VoiceParticipant {
        member_id: rec.member,
        voice_session: rec.session,
        key_package: with_key.then(|| Opaque(rec.key_package.clone())),
        member_public_key,
        self_mute: rec.self_mute,
        self_deaf: rec.self_deaf,
        server_mute,
        server_deaf,
        can_speak: rec.can_speak,
        self_video: rec.self_video,
        self_stream: rec.self_stream,
    })
}

/// A live event for `audience`, outside any command (the actor is `actor`).
pub(crate) fn live(
    c: CommunityId,
    ch: Option<ChannelId>,
    audience: Audience,
    event: &Event,
    actor: Option<MemberId>,
    now: u64,
) -> Result<LiveEvent, ServiceError> {
    Ok(LiveEvent {
        community: c,
        audience,
        json: event_envelope(event, c, ch, "live", now, actor)?,
    })
}

/// The channel's viewers and participants (who hear about joins, leaves and changes), plus
/// `extra`. Resolved when pushed, among the members online only.
fn watchers(
    tx: &Connection,
    c: CommunityId,
    ch: ChannelId,
    extra: Option<MemberId>,
) -> Result<Audience, ServiceError> {
    let mut also: Vec<MemberId> = voice::in_channel(tx, c, ch)?
        .iter()
        .map(|p| p.member)
        .collect();
    also.extend(extra);
    Ok(Audience::Watchers {
        channel: ch,
        also,
        except: Vec::new(),
    })
}

/// Ends `rec`'s stay and returns the `voice.left` to push: to the viewers, the remaining
/// participants and the member itself.
pub(crate) fn end_stay(
    tx: &Connection,
    c: CommunityId,
    rec: &ParticipantRecord,
    (reason, moved_to): (VoiceLeftReason, Option<ChannelId>),
    actor: Option<MemberId>,
    now: u64,
) -> Result<LiveEvent, ServiceError> {
    voice::delete(tx, c, rec.member)?;
    let event = Event::VoiceLeft(VoiceLeft {
        channel_id: rec.channel,
        member_id: rec.member,
        voice_session: rec.session,
        reason,
        moved_to,
    });
    let to = watchers(tx, c, rec.channel, Some(rec.member))?;
    live(c, Some(rec.channel), to, &event, actor, now)
}

/// `voice.updated` for `rec` to the channel's watchers.
pub(crate) fn updated(
    tx: &Connection,
    c: CommunityId,
    rec: &ParticipantRecord,
    actor: Option<MemberId>,
    now: u64,
) -> Result<LiveEvent, ServiceError> {
    let event = Event::VoiceUpdated(VoiceUpdated {
        channel_id: rec.channel,
        participant: participant(tx, c, rec, false)?,
    });
    let to = watchers(tx, c, rec.channel, None)?;
    live(c, Some(rec.channel), to, &event, actor, now)
}

/// The voice channel `ch` as the actor sees it: `NOT_FOUND` when invisible, `BAD_REQUEST`
/// when it is not a voice channel.
pub(crate) fn voice_channel(ctx: &Ctx<'_>, ch: ChannelId) -> Result<ChannelView, ServiceError> {
    let view = ctx.visible_channel(ch)?;
    if view.rec.kind != ChannelKind::Voice {
        return Err(ErrorBody::bad_request(Some("channel_id")).into());
    }
    Ok(view)
}

/// The actor's stay, and `to`'s stay when it is in the same channel (and not the actor).
pub(crate) fn peer(
    ctx: &Ctx<'_>,
    to: MemberId,
) -> Result<(ParticipantRecord, Option<ParticipantRecord>), ServiceError> {
    let actor = ctx.actor()?;
    let c = actor.community;
    let me = voice::get(ctx.tx, c, actor.id())?.ok_or_else(not_in_voice)?;
    let other =
        voice::get(ctx.tx, c, to)?.filter(|p| p.channel == me.channel && p.member != me.member);
    Ok((me, other))
}
