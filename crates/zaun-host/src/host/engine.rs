//! The engine's configuration from a [`HostConfig`], and voice from `[voice]`.

use zaun_community_engine::{EngineConfig, VoiceConfig};
use zaun_community_protocol::command::object::IceServer;

use super::config::HostConfig;
use crate::budget::TEXT_BUDGET;
use crate::config::{VoiceFile, is_turn};
use crate::error::HostError;

/// The engine's voice configuration from `[voice]`, with the TURN credentials (if a file is
/// named) on every TURN URL. The host re-reads the file on each `voice.join`
/// ([`HostConfig::ice_credentials_file`]); these are the ones read at start.
///
/// # Errors
/// [`HostError`] when the credentials file is unsafe or malformed.
pub fn voice_config(file: &VoiceFile) -> Result<VoiceConfig, HostError> {
    let credentials = file
        .ice_credentials_file
        .as_deref()
        .map(crate::turn::ice_credentials::read)
        .transpose()?;
    let ice_servers = file
        .ice_servers
        .iter()
        .map(|url| {
            let creds = credentials.as_ref().filter(|_| is_turn(url));
            IceServer {
                urls: vec![url.clone()],
                username: creds.map(|c| c.username.clone()),
                credential: creds.map(|c| c.credential.clone()),
            }
        })
        .collect();
    Ok(VoiceConfig {
        mesh_max: file.mesh_max,
        ice_servers,
        ice_policy: file.ice_policy,
    })
}

impl HostConfig {
    /// The engine's configuration, with the text budget `simplex-client` allows.
    #[must_use]
    pub fn engine_config(&self) -> EngineConfig {
        let attachments = self.attachments.filter(|_| self.file_servers());
        EngineConfig {
            text_budget: TEXT_BUDGET,
            in_flight_window: self.in_flight_window,
            creation: self.creation.clone(),
            file_servers: match attachments {
                Some(_) => self.file_server_list(),
                None => Vec::new(),
            },
            attachments,
            relay_check: Some(crate::files::relay::check),
            voice: self.voice.clone(),
            expressions: self.expressions,
            bots: self
                .bots
                .enabled
                .then(|| crate::bots::convert::policy(&self.bots)),
            ..EngineConfig::default()
        }
    }
}
