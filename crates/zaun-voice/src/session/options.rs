//! [`VoiceOptions`] and [`JoinConfig`]: how a session joins.

use crate::prelude::*;

use std::net::IpAddr;
use std::time::Duration;

use crate::pins::Pins;

/// How a voice session connects. By default media goes through the host's TURN relay.
#[derive(Debug, Clone, Default)]
pub struct VoiceOptions {
    /// Also offer peers a direct path, when the host allows it.
    pub allow_direct: bool,
    /// The address the socket binds to; `None` takes the one that reaches the relay.
    pub host_ip: Option<IpAddr>,
    /// Join muted.
    pub self_mute: bool,
    /// Join deafened: incoming audio is dropped, peers wrap this stay none of their keys, and
    /// keys that reach it anyway are not installed.
    pub self_deaf: bool,
    /// Never listen: join deafened and stay so whatever [`VoiceSession::set_self`](super::VoiceSession::set_self) says. A
    /// hosted bot's stay runs inside the host, which must never hold members' media keys
    /// (ADR-0020).
    pub never_listen: bool,
    /// Extra certificate authorities (DER) for `turns:` relays.
    pub turn_tls_roots: Vec<Vec<u8>>,
    /// End the stay ([`VoiceEvent::Ended`] without a reason) once every participant it
    /// reached has been unreachable this long, so the application can join again. A TURN
    /// server that restarts forgets the allocation silently, and the stay would only learn
    /// at the next refresh, up to half an hour later. A participant never reached, or an
    /// empty channel, does not count. `None` (the default) never ends the stay for this:
    /// one participant's network failing looks the same.
    pub end_when_stranded: Option<Duration>,
    /// The peers' candidate addresses a direct path may try; `None` tries all of them. A
    /// stay that runs inside a server (a hosted bot's) passes a check for public addresses, so
    /// a peer cannot make the server probe its own network. Paths through the relay are the
    /// TURN server's to police.
    pub direct_peers: Option<fn(IpAddr) -> bool>,
    /// Rewrites this stay's SDP offers and answers before they are sealed. Tests only: the
    /// host cannot read signals, so a test that stands in for a browser's SDP does it here.
    #[doc(hidden)]
    pub rewrite_sdp: Option<fn(String) -> String>,
}

/// What a stay needs besides its link.
pub struct JoinConfig {
    /// The member's signing key: key packages and sender keys are signed with it.
    pub member_key: SecretKey,
    /// The community.
    pub community: CommunityId,
    /// The voice channel.
    pub channel: ChannelId,
    /// This member.
    pub me: MemberId,
    /// Connection choices.
    pub options: VoiceOptions,
    /// How peers' member keys are trusted.
    pub pins: Box<dyn Pins>,
    /// Wall time in ms (key packages are stamped with it).
    pub wall: Box<dyn Fn() -> u64 + Send>,
}

impl std::fmt::Debug for JoinConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JoinConfig")
            .field("community", &self.community)
            .field("channel", &self.channel)
            .field("me", &self.me)
            .finish_non_exhaustive()
    }
}
