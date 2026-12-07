//! `session.hello` and its `session.welcome` response (specification §6.2).

use crate::prelude::*;

use serde_json::{Map, Value};

use super::object::Binding;
use super::{BodyError, Validate, check};
use crate::ids::{Challenge, DescriptorHash, HostId, Incarnation, Nonce};
use crate::json::SignedJson;
use crate::keys::PublicKey;
use crate::limits::CAPABILITIES;

/// `session.hello` (§6.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// The client's supported protocol range.
    pub versions: Versions,
    /// Fresh per hello; echoed in the host's proof.
    pub client_nonce: Nonce,
    /// ≤ 32 entries, each ≤ 64 bytes; unknown ones are ignored by the host.
    pub capabilities: Vec<String>,
    /// Unbound only: the community the client intends to join. Required, may be `null`.
    #[serde(deserialize_with = "check::nullable::deserialize")]
    pub community_id: Option<CommunityId>,
    /// The hash of the verified descriptor the client holds for the bound or requested
    /// community. A host whose current descriptor has this hash leaves the pair out of the
    /// welcome. Absent when the client holds none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_descriptor: Option<DescriptorHash>,
}

/// `{min, max}` protocol versions (§1.1, §6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    /// Lowest supported version (≥ 1).
    pub min: u16,
    /// Highest supported version (≥ `min`).
    pub max: u16,
}

impl Validate for Hello {
    fn validate(&self) -> Result<(), BodyError> {
        check::range("versions.min", self.versions.min, 1, u16::MAX)?;
        check::range(
            "versions.max",
            self.versions.max,
            self.versions.min,
            u16::MAX,
        )?;
        let (count, bytes) = CAPABILITIES;
        check::count("capabilities", self.capabilities.len(), count)?;
        match self.capabilities.iter().any(|c| c.len() > bytes) {
            true => Err(BodyError::too_large("capabilities", bytes)),
            false => Ok(()),
        }
    }
}

/// `session.welcome` (§6.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Welcome {
    /// The negotiated version.
    pub version: u16,
    /// The host key; `host_id` derives from it.
    pub host_public_key: PublicKey,
    /// The host id.
    pub host_id: HostId,
    /// Fresh; valid until the next hello or 10 minutes.
    pub host_challenge: Challenge,
    /// The host database's incarnation (§6.3): a client that stored another one drops its
    /// cursors and resyncs.
    pub incarnation: Incarnation,
    /// Signed `HostSessionProof` (§4.5).
    pub proof: SignedJson,
    /// Intersection of both sides' capabilities.
    pub capabilities: Vec<String>,
    /// Effective limits (§12) the client MUST respect.
    ///
    /// SPEC: the key names are never defined; kept as an opaque object.
    pub limits: Map<String, Value>,
    /// The connection's binding, if bound.
    pub binding: Option<Binding>,
    /// The bound or requested community's signed descriptor; `null` also when it has the
    /// hello's `held_descriptor` hash (the client uses its own).
    pub descriptor: Option<SignedJson>,
    /// Its signed delegation.
    pub delegation: Option<SignedJson>,
    /// What the host accepts as attachments (§8.5); absent when it takes none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachments: Option<HostAttachments>,
    /// How this host runs voice (§8.12); absent when voice is off. A client asks the user
    /// before the first join with it (who learns their address depends on `ice_policy`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<HostVoice>,
    /// The custom emoji and stickers this host keeps per community (§8.16); absent when it
    /// keeps none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expressions: Option<HostExpressions>,
}

/// `session.welcome.expressions` (§8.16): how many custom emoji and stickers a community may
/// have here and the bytes they may take together. The per-image caps are the protocol's
/// ([`crate::expression`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostExpressions {
    /// Custom emoji per community.
    pub max_emojis: u32,
    /// Stickers per community.
    pub max_stickers: u32,
    /// Image bytes per community, emoji and stickers together.
    pub max_bytes: u64,
}

/// `session.welcome.voice` (§6.2, §8.12).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostVoice {
    /// Most participants in one voice channel on this host (2 to `VOICE_MESH_MAX`).
    pub mesh_max: u32,
    /// The ICE policy `voice.join` will answer with.
    pub ice_policy: super::object::IcePolicy,
}

/// `session.welcome.attachments` (§8.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostAttachments {
    /// The largest file the host takes, bytes.
    pub max_bytes: u64,
    /// The XFTP servers (`xftp://…`) the host downloads uploads from. A member's client
    /// uploads only to these; the host never fetches from any other server, so an upload
    /// to another one fails with `failure: file_server`.
    pub file_servers: Vec<String>,
    /// How long a relay-only attachment stays downloadable after its upload, seconds: the
    /// file servers' retention less the time a reader needs to fetch it.
    pub relay_ttl_s: u64,
    /// Whether the host keeps files at all (`attachment.upload { keep: true }`,
    /// `attachment.keep`); `false` refuses both with `FORBIDDEN{reason: "no_storage"}`.
    pub keep: bool,
}
