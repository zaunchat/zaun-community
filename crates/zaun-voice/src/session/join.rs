//! `voice.join` and the stay's threads.

use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{bounded, unbounded};
use zaun_community_protocol::command::object::Opaque;
use zaun_community_protocol::command::voice::Join;
use zaun_community_protocol::ids::MemberId;

use super::{JoinConfig, VoiceLink, VoiceSession};
use crate::error::{Error, Result};
use crate::keys::StayKeys;
use crate::media::{self, Input};
use crate::{policy, relay, worker};

/// Events a voice session keeps for a slow reader; past this, audio is dropped first.
const EVENT_QUEUE: usize = 512;

impl VoiceSession {
    /// Joins `config.channel` (`voice.join`) and connects to everyone in it. Returns once the
    /// relay allocation is up (at most about 8 s). Feed the host's `voice.*` events to
    /// [`host_event`](Self::host_event) from then on.
    ///
    /// # Errors
    /// [`Error::Host`] when the host refused; [`Error::Voice`] when the keys, the media policy
    /// or the relay cannot be used (the stay leaves again).
    pub fn join(link: Arc<dyn VoiceLink>, config: JoinConfig) -> Result<Self> {
        let JoinConfig {
            member_key,
            community,
            channel,
            me,
            options,
            pins,
            wall,
        } = config;
        let keys = StayKeys::new(member_key, community, channel, me, wall(), pins)
            .map_err(|e| Error::Voice(format!("voice keys: {e}")))?;
        let body = Join {
            channel_id: Some(channel),
            key_package: Opaque(keys.key_package()),
            self_mute: options.self_mute,
            self_deaf: options.self_deaf || options.never_listen,
        };
        let joined = link.join(body).map_err(Error::Host)?;
        let present: Vec<MemberId> = joined
            .participants
            .iter()
            .map(|p| p.member_id)
            .filter(|m| *m != me)
            .collect();
        let refuse = |text: &str| {
            link.leave();
            Err(Error::Voice(text.into()))
        };
        let mut paths = match policy::decide(joined.ice_policy, options.allow_direct) {
            Ok(p) => p,
            Err(refusal) => return refuse(refusal.text()),
        };
        let mut notice = None;
        let turn = if paths.relay {
            match relay::servers(&joined.ice_servers) {
                Ok(servers) => servers,
                Err(why) if paths.host => {
                    paths = policy::Paths::DIRECT;
                    notice = Some(format!("{}; using the direct path only", why.text()));
                    Vec::new()
                }
                Err(why) => return refuse(why.text()),
            }
        } else {
            Vec::new()
        };
        let tls = if turn.iter().any(|s| matches!(s.leg, relay::Leg::Tls(_))) {
            match relay::tls_config(&options.turn_tls_roots) {
                Ok(config) => Some(config),
                Err(text) => return refuse(&text),
            }
        } else {
            None
        };
        let roster = joined
            .participants
            .iter()
            .filter(|p| p.voice_session != joined.voice_session && p.member_id != me)
            .map(|p| (p.voice_session, p.member_id))
            .collect();
        let (input, inbox) = unbounded();
        let (out, events) = bounded(EVENT_QUEUE);
        let (cmds, cmd_rx) = unbounded();
        let can_send = Arc::new(AtomicBool::new(false));
        let (ready, started) = bounded(1);
        let refused = Arc::new(AtomicU64::new(0));
        let start = media::Start {
            refused: Arc::clone(&refused),
            me,
            joined: joined.clone(),
            keys,
            paths,
            turn,
            tls,
            notice,
            host_ip: options.host_ip,
            self_mute: options.self_mute,
            self_deaf: options.self_deaf,
            never_listen: options.never_listen,
            wall,
            stranded: options.end_when_stranded,
            reach: options.direct_peers,
            rewrite_sdp: options.rewrite_sdp,
        };
        let spawned = media::spawn(
            start,
            input.clone(),
            inbox,
            out.clone(),
            cmds,
            Arc::clone(&can_send),
            ready,
        );
        let mut threads = match spawned {
            Ok(t) => t,
            Err(e) => return refuse(&e),
        };
        match worker::spawn(Arc::clone(&link), cmd_rx, out) {
            Ok(w) => threads.push(w),
            Err(e) => {
                let _ = input.send(Input::Stop);
                return refuse(&format!("thread: {e}"));
            }
        }
        let session = Self {
            community,
            channel: joined.channel_id,
            session: joined.voice_session,
            input,
            events,
            can_send,
            refused,
            link,
            threads,
            present,
            left: false,
            roster: Mutex::new(roster),
        };
        let wait = media::ALLOCATE_WITHIN + Duration::from_secs(2);
        match started.recv_timeout(wait) {
            Ok(Ok(())) => Ok(session),
            Ok(Err(text)) => {
                session.leave();
                Err(Error::Voice(text))
            }
            Err(_) => {
                session.leave();
                Err(Error::Voice("the media thread did not start".into()))
            }
        }
    }
}
