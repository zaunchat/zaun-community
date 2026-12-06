//! Voice channels (specification §8.12): `voice.join`, `voice.leave`, `voice.update`,
//! `voice.signal`, `voice.keys`, `voice.moderate` (`voice.keys.request` is
//! `voice_keys_request`), and [`reconcile`], which ends the stays of members who lost access
//! or their connection.
//!
//! The host never handles media. It keeps who is in which voice channel, relays signalling
//! and wrapped keys to the one participant they name (live, never stored), and announces
//! joins, leaves and changes to the channel's viewers. Key packages and wrapped keys are
//! opaque bytes here.

use rusqlite::Connection;
use serde_json::json;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::command::object::{BotKind, Empty, Opaque, VoiceParticipant};
use zaun_community_protocol::command::voice::{Join, Joined, Keys, Moderate, Signal, Update};
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::event::{
    Event, VoiceJoined, VoiceKeys, VoiceLeft, VoiceLeftReason, VoiceSignal, VoiceUpdated,
};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, VoiceSessionId};
use zaun_community_protocol::keys::PublicKey;
use zaun_community_protocol::model::ChannelKind;
use zaun_community_protocol::permissions::act_on;

use crate::VoiceConfig;
use crate::repo::voice::{self, ParticipantRecord};
use crate::service::{
    Actor, Audience, ChannelView, Ctx, Handled, LiveEvent, ServiceError, event_envelope, ok,
};

fn config(ctx: &Ctx<'_>) -> Result<VoiceConfig, ServiceError> {
    ctx.host
        .voice
        .clone()
        .ok_or_else(|| ErrorBody::unsupported_feature("voice").into())
}

fn not_in_voice() -> ServiceError {
    ErrorBody::conflict(Reason::InvalidState).into()
}

/// Whether `a` may stay in voice channel `view`: it can view it and holds `CONNECT` (a timeout
/// or a `restrict_voice` lockdown removes it). Also answers `SPEAK`.
fn access(a: &Actor, view: &ChannelView, now: u64) -> Option<bool> {
    if !a.state().is_admitted() || view.rec.kind != ChannelKind::Voice || !view.visible_to(a, now) {
        return None;
    }
    let p = a.resolver(now).channel(&view.input()).effective;
    p.contains(P::CONNECT).then(|| p.contains(P::SPEAK))
}

/// What voice may do with `m`, when it is a bot: `None` for a member.
struct BotVoice {
    /// It holds the `voice` capability (ADR-0020); without it a bot never stays in voice.
    granted: bool,
    /// The host runs it: it is always deafened, so members wrap it none of their media keys
    /// and the host never holds them.
    hosted: bool,
}

fn bot_voice(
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
fn may_stay(
    tx: &Connection,
    a: &Actor,
    view: &ChannelView,
    now: u64,
) -> Result<Option<bool>, ServiceError> {
    if bot_voice(tx, a.community, a.id(), None)?.is_some_and(|b| !b.granted) {
        return Ok(None);
    }
    Ok(access(a, view, now))
}

/// The wire participant of a stay; `with_key` adds its key package.
fn participant(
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
    })
}

/// The channel's current participants without key packages, for `sync.snapshot`.
///
/// # Errors
/// SQLite errors.
pub fn roster(
    tx: &Connection,
    c: CommunityId,
    ch: ChannelId,
) -> Result<Vec<VoiceParticipant>, ServiceError> {
    voice::in_channel(tx, c, ch)?
        .iter()
        .map(|r| participant(tx, c, r, false))
        .collect()
}

/// A live event for `audience`, outside any command (the actor is `actor`).
fn live(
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
fn end_stay(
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
fn updated(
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
fn voice_channel(ctx: &Ctx<'_>, ch: ChannelId) -> Result<ChannelView, ServiceError> {
    let view = ctx.visible_channel(ch)?;
    if view.rec.kind != ChannelKind::Voice {
        return Err(ErrorBody::bad_request(Some("channel_id")).into());
    }
    Ok(view)
}

/// `voice.join`: `VIEW_CHANNEL` and `CONNECT`, not timed out, not waiting; at most
/// `min(user_limit, mesh_max)` participants. A stay in another channel (or this one) ends
/// first.
///
/// # Errors
/// `UNSUPPORTED_FEATURE`, `NOT_FOUND`, `BAD_REQUEST`, `FORBIDDEN`, `TIMED_OUT`,
/// `CONFLICT{limit_reached}`, `INTERNAL`.
pub fn join(ctx: &mut Ctx<'_>, body: &Join) -> Handled {
    let cfg = config(ctx)?;
    let ch = ctx
        .envelope
        .channel_id
        .or(body.channel_id)
        .ok_or_else(|| ErrorBody::bad_request(Some("channel_id")))?;
    let view = voice_channel(ctx, ch)?;
    let resolved = ctx.require(Some(&view), false, P::empty())?;
    let actor = ctx.actor()?.clone();
    let (c, me, now) = (actor.community, actor.id(), ctx.now_ms);
    // A bot joins voice only with the `voice` capability (ADR-0020), on top of CONNECT.
    let bot = bot_voice(ctx.tx, c, me, ctx.host.bots.as_ref())?;
    if bot.as_ref().is_some_and(|b| !b.granted) {
        return Err(ErrorBody::forbidden(None, Some(Reason::Ceiling)).into());
    }
    // SPEC: §8.13 — a hosted bot is a participant the host runs; it is listed deafened
    // whatever it asks, so members' clients never wrap their media keys to it (ADR-0020).
    let self_deaf = body.self_deaf || bot.is_some_and(|b| b.hosted);
    let others: Vec<ParticipantRecord> = voice::in_channel(ctx.tx, c, ch)?
        .into_iter()
        .filter(|p| p.member != me)
        .collect();
    let cap = view
        .rec
        .user_limit
        .map_or(cfg.mesh_max, |n| n.min(cfg.mesh_max));
    if others.len() >= usize::try_from(cap).unwrap_or(usize::MAX) {
        return Err(ErrorBody::conflict(Reason::LimitReached).into());
    }
    if let Some(old) = voice::get(ctx.tx, c, me)? {
        let left = end_stay(
            ctx.tx,
            c,
            &old,
            (VoiceLeftReason::Left, None),
            Some(me),
            now,
        )?;
        ctx.live.push(left);
    }
    let rec = ParticipantRecord {
        member: me,
        channel: ch,
        conn_id: ctx.session.conn_id,
        session: ctx.new_id(VoiceSessionId::random)?,
        key_package: body.key_package.as_bytes().to_vec(),
        self_mute: body.self_mute,
        self_deaf,
        can_speak: resolved.effective.contains(P::SPEAK),
        joined_at: now,
    };
    voice::insert(ctx.tx, c, &rec)?;
    // The other participants get the key package; the channel's other viewers do not.
    let peers: Vec<MemberId> = others.iter().map(|p| p.member).collect();
    let mut except = peers.clone();
    except.push(me);
    let viewers = Audience::Watchers {
        channel: ch,
        also: Vec::new(),
        except,
    };
    for (to, with_key) in [(Audience::Members(peers), true), (viewers, false)] {
        let event = Event::VoiceJoined(VoiceJoined {
            channel_id: ch,
            participant: participant(ctx.tx, c, &rec, with_key)?,
        });
        ctx.emit_live(to, &event)?;
    }
    let mut participants = others
        .iter()
        .map(|p| participant(ctx.tx, c, p, true))
        .collect::<Result<Vec<_>, _>>()?;
    participants.push(participant(ctx.tx, c, &rec, true)?);
    ok(&Joined {
        channel_id: ch,
        voice_session: rec.session,
        participants,
        ice_servers: cfg.ice_servers_with(ctx.host.ice_credentials.current()),
        ice_policy: cfg.policy(),
        mesh_max: cfg.mesh_max,
    })
}

/// `voice.leave`: ends the member's stay, if any.
///
/// # Errors
/// `INTERNAL`.
pub fn leave(ctx: &mut Ctx<'_>) -> Handled {
    let actor = ctx.actor()?.clone();
    if let Some(rec) = voice::get(ctx.tx, actor.community, actor.id())? {
        let left = end_stay(
            ctx.tx,
            actor.community,
            &rec,
            (VoiceLeftReason::Left, None),
            Some(actor.id()),
            ctx.now_ms,
        )?;
        ctx.live.push(left);
    }
    ok(&Empty {})
}

/// `voice.update`: the member's own mute and deafen. A hosted bot never undeafens.
///
/// # Errors
/// `CONFLICT{invalid_state}` outside voice, `BAD_REQUEST{self_deaf}` for a hosted bot that
/// undeafens, `INTERNAL`.
pub fn update(ctx: &mut Ctx<'_>, body: &Update) -> Handled {
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    let mut rec = voice::get(ctx.tx, c, actor.id())?.ok_or_else(not_in_voice)?;
    if body.self_deaf == Some(false)
        && bot_voice(ctx.tx, c, rec.member, None)?.is_some_and(|b| b.hosted)
    {
        return Err(ErrorBody::bad_request(Some("self_deaf")).into());
    }
    rec.self_mute = body.self_mute.unwrap_or(rec.self_mute);
    rec.self_deaf = body.self_deaf.unwrap_or(rec.self_deaf);
    voice::set_self(ctx.tx, c, rec.member, rec.self_mute, rec.self_deaf)?;
    let event = updated(ctx.tx, c, &rec, Some(actor.id()), ctx.now_ms)?;
    ctx.live.push(event);
    ok(&Empty {})
}

/// The actor's stay, and `to`'s stay when it is in the same channel (and not the actor).
pub(super) fn peer(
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

/// `voice.signal`: relays `data` to one other participant of the same channel, live.
///
/// # Errors
/// `CONFLICT{invalid_state}` outside voice, `NOT_FOUND` for anyone else (or a stale
/// `voice_session`), `INTERNAL`.
pub fn signal(ctx: &mut Ctx<'_>, body: &Signal) -> Handled {
    let (me, other) = peer(ctx, body.to)?;
    let other = other
        .filter(|p| p.session == body.voice_session)
        .ok_or_else(ErrorBody::not_found)?;
    let event = Event::VoiceSignal(VoiceSignal {
        from: me.member,
        voice_session: me.session,
        data: body.data.clone(),
    });
    ctx.emit_live(Audience::Members(vec![other.member]), &event)?;
    ok(&Empty {})
}

/// `voice.keys`: relays each wrapped key to its participant, live. Entries for members no
/// longer in the channel are dropped (they may have just left). At most `mesh_max − 1`
/// entries: the body's own check allows the largest mesh any host has.
///
/// # Errors
/// `UNSUPPORTED_FEATURE`, `BAD_REQUEST{keys}` beyond this host's mesh,
/// `CONFLICT{invalid_state}` outside voice, `INTERNAL`.
pub fn keys(ctx: &mut Ctx<'_>, body: &Keys) -> Handled {
    let cfg = config(ctx)?;
    if body.keys.len() >= usize::try_from(cfg.mesh_max).unwrap_or(usize::MAX) {
        return Err(ErrorBody::bad_request(Some("keys")).into());
    }
    for entry in &body.keys {
        let (me, other) = peer(ctx, entry.to)?;
        let Some(other) = other else { continue };
        let event = Event::VoiceKeys(VoiceKeys {
            from: me.member,
            voice_session: me.session,
            epoch: body.epoch,
            sender_keys: body.sender_keys.clone(),
            wrapped: entry.wrapped.clone(),
        });
        ctx.emit_live(Audience::Members(vec![other.member]), &event)?;
    }
    ok(&Empty {})
}

/// `voice.moderate`: server mute (`MUTE_MEMBERS`), server deafen (`DEAFEN_MEMBERS`), move or
/// disconnect (`MOVE_MEMBERS`, in both channels for a move), in the target's voice channel
/// (community-wide for a target outside voice); H1 and H2; audited.
///
/// # Errors
/// `UNSUPPORTED_FEATURE`, `NOT_FOUND`, `FORBIDDEN`, `BAD_REQUEST`, `CONFLICT{invalid_state}`
/// (a move or disconnect of a member outside voice, or a move the member could not join),
/// `INTERNAL`.
pub fn moderate(ctx: &mut Ctx<'_>, body: &Moderate) -> Handled {
    let cfg = config(ctx)?;
    let actor = ctx.actor()?.clone();
    let (c, now) = (actor.community, ctx.now_ms);
    let target = Actor::load(ctx.tx, c, body.member_id, now)?
        .filter(|t| t.state().is_admitted())
        .ok_or_else(ErrorBody::not_found)?;
    let mut bits = P::empty();
    if body.server_mute.is_some() {
        bits |= P::MUTE_MEMBERS;
    }
    if body.server_deaf.is_some() {
        bits |= P::DEAFEN_MEMBERS;
    }
    if body.move_to.is_some() || body.disconnect {
        bits |= P::MOVE_MEMBERS;
    }
    let stay = voice::get(ctx.tx, c, target.id())?;
    let view = match &stay {
        Some(s) => Some(ctx.visible_channel(s.channel)?),
        None if body.move_to.is_some() || body.disconnect => return Err(not_in_voice()),
        None => None,
    };
    ctx.require(view.as_ref(), false, bits)?;
    act_on(&actor.party(now), &target.party(now), true).map_err(|d| ctx.deny(&d))?;
    let destination = match body.move_to {
        Some(to) => {
            let dest = voice_channel(ctx, to)?;
            ctx.require(Some(&dest), false, P::MOVE_MEMBERS)?;
            let full = voice::in_channel(ctx.tx, c, to)?.len()
                >= usize::try_from(cfg.mesh_max).unwrap_or(usize::MAX);
            if may_stay(ctx.tx, &target, &dest, now)?.is_none() || full {
                return Err(not_in_voice());
            }
            Some(to)
        }
        None => None,
    };
    let before = voice::moderation(ctx.tx, c, target.id())?;
    let after = (
        body.server_mute.unwrap_or(before.0),
        body.server_deaf.unwrap_or(before.1),
    );
    voice::set_moderation(ctx.tx, c, target.id(), after, now)?;
    if let Some(s) = &stay {
        let ends = match (destination, body.disconnect) {
            (Some(to), _) => Some((VoiceLeftReason::Moved, Some(to))),
            (None, true) => Some((VoiceLeftReason::Disconnect, None)),
            (None, false) => None,
        };
        let event = match ends {
            Some(why) => end_stay(ctx.tx, c, s, why, Some(actor.id()), now)?,
            None => updated(ctx.tx, c, s, Some(actor.id()), now)?,
        };
        ctx.live.push(event);
    }
    ctx.audit(
        "voice.moderate",
        ("member", Some(target.id().as_bytes().to_vec())),
        stay.as_ref().map(|s| s.channel),
        None,
        &json!({
            "server_mute": [before.0, after.0],
            "server_deaf": [before.1, after.1],
            "move_to": destination,
            "disconnect": body.disconnect,
        }),
    )?;
    ok(&Empty {})
}

/// The member's own `voice.updated`, unchanged, to the member alone: the probe the host
/// sends a voice participant whose connection has been quiet, so that a client still there
/// acks it (§10.5) and one whose tab closed is found out (specification §8.12).
///
/// # Errors
/// SQLite or serialisation errors.
pub fn probe(
    tx: &Connection,
    c: CommunityId,
    rec: &ParticipantRecord,
    now: u64,
) -> Result<LiveEvent, ServiceError> {
    let event = Event::VoiceUpdated(VoiceUpdated {
        channel_id: rec.channel,
        participant: participant(tx, c, rec, false)?,
    });
    live(
        c,
        Some(rec.channel),
        Audience::Members(vec![rec.member]),
        &event,
        None,
        now,
    )
}

/// Ends the stays in `c` that may no longer last, and announces changed `can_speak` values:
/// a member no longer admitted, a bot without its `voice` grant, a channel gone or no longer
/// visible, `CONNECT` lost (timeout, lockdown, roles, overrides), or a stay whose joining
/// connection closed or no longer binds the member (`live(member, conn_id)` answers that).
/// Runs after every command that can change access, when a connection closes, and once a
/// second.
///
/// # Errors
/// SQLite or serialisation errors.
pub fn reconcile(
    tx: &Connection,
    c: CommunityId,
    now: u64,
    live_conn: impl Fn(MemberId, i64) -> bool,
) -> Result<Vec<LiveEvent>, ServiceError> {
    let mut out = Vec::new();
    for rec in voice::of_community(tx, c)? {
        let actor = Actor::load(tx, c, rec.member, now)?;
        let view = ChannelView::load(tx, c, rec.channel)?;
        let speak = match actor.as_ref().zip(view.as_ref()) {
            Some((a, v)) => may_stay(tx, a, v, now)?,
            None => None,
        };
        // Lost access first: a kick or ban also closes the connection.
        let reason = match speak {
            None => VoiceLeftReason::Access,
            Some(_) if !live_conn(rec.member, rec.conn_id) => VoiceLeftReason::Disconnected,
            Some(speak) if speak == rec.can_speak => continue,
            Some(speak) => {
                voice::set_can_speak(tx, c, rec.member, speak)?;
                let rec = ParticipantRecord {
                    can_speak: speak,
                    ..rec
                };
                out.push(updated(tx, c, &rec, None, now)?);
                continue;
            }
        };
        out.push(end_stay(tx, c, &rec, (reason, None), None, now)?);
    }
    Ok(out)
}
