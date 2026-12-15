//! `voice.join` (specification §8.12).

use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::command::voice::{Join, Joined};
use zaun_community_protocol::event::{VoiceJoined, VoiceLeftReason};
use zaun_community_protocol::ids::VoiceSessionId;
use zaun_community_protocol::limits::VOICE_BITRATE_DEFAULT;

use crate::prelude::*;
use crate::repo::voice;
use crate::repo::voice::ParticipantRecord;
use crate::service::voice::shared::{bot_voice, config, end_stay, participant, voice_channel};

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
        self_video: false,
        self_stream: false,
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
        // `voice_channel` checked the kind.
        bitrate: view.rec.bitrate.unwrap_or(VOICE_BITRATE_DEFAULT),
    })
}
