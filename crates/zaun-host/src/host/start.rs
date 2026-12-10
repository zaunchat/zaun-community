//! [`Host`]: the engine over SimpleX, for the daemon and for "host from my device" (ADR-0012).

use std::sync::Arc;

use zaun_community_engine::clock::{Clock, SystemClock};
use zaun_community_engine::{Engine, HostKeys, IceCredentialSource};
use zaun_community_protocol::ids::HostId;
use zaun_community_protocol::keys::PublicKey;

use super::config::HostConfig;
use crate::prelude::*;
use crate::runtime::{Core, Pipeline};
use crate::transport::SimplexTransport;
use crate::turn::ice_credentials::CredentialsFile;
use crate::turn::rest::TurnRest;

/// A running community host: the engine, its SimpleX client and the threads between them.
/// Embedded and standalone hosts run this same type with the same engine.
#[derive(Debug)]
pub struct Host {
    pub(super) transport: Arc<SimplexTransport>,
    pub(super) pipeline: Pipeline,
    pub(super) address: String,
    pub(super) host_id: HostId,
    pub(super) public_key: PublicKey,
    pub(super) log: Logger,
    pub(super) stopped: bool,
    /// Hosted bots (ADR-0019), when `[bots] enabled`.
    pub(super) bots: Option<crate::bots::Bots>,
    pub(super) _lock: StoreLock,
}

impl Host {
    /// Opens `<data_dir>/host.db`, starts the SimpleX client on its own store, makes (or
    /// reuses) the host's address and starts serving.
    ///
    /// # Errors
    /// [`HostError`] when the configuration is unusable, another host holds the store, the
    /// engine does not open, or the client cannot start or reach a relay.
    pub fn start(mut config: HostConfig) -> Result<Self, HostError> {
        // Before the engine reads `[bots]`: bots that could never load are off everywhere,
        // `bot.*` over the protocol included, rather than failing one by one.
        crate::bots::wx::bots_or_off(
            &mut config.bots,
            Logger::new(config.log_level),
            zaun_bot_runtime::wx::executable_memory,
        );
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let db = config.data_dir.join("host.db");
        let host_key = config.host_key.clone();
        let secret_file = config.secret_key_file.clone();
        let engine_config = config.engine_config();
        let limits = config.limits.clone();
        let engine_clock = Arc::clone(&clock);
        let packages = Files::new(&config.simplex_dir);
        let images = crate::files::ExpressionFiles::new(&config.simplex_dir);
        let log = Logger::new(config.log_level);
        let ice: Option<Box<dyn IceCredentialSource>> = match (
            &config.voice,
            &config.ice_credentials_file,
            &config.turn_secret_file,
        ) {
            (Some(_), Some(path), _) => Some(Box::new(CredentialsFile::open(path.clone(), log)?)),
            (Some(_), None, Some(path)) => Some(Box::new(TurnRest::open(
                path,
                config.turn_credential_ttl_s,
                Arc::clone(&clock),
            )?)),
            _ => None,
        };
        // The badge source of app installs: verified offline with the configured registry
        // keys (`integration.md` section 5).
        let sources = config
            .bots
            .enabled
            .then(|| crate::registry::load(&config.bots, log))
            .transpose()?
            .map(|r| {
                let seen = Layout::new(config.data_dir.clone()).registry_seen();
                crate::registry::OfflineSources::new(r, &seen, Some(log))
            });
        Self::start_with(config, clock, move || {
            // Opened here, once the data directory exists and the store lock is held: the
            // first start of a host made before `secret.key` writes it.
            let keys = HostKeys {
                host: host_key,
                secret: crate::keys::secret_file::load_or_create(&secret_file)?,
            };
            let mut engine = Engine::open(&db, keys, engine_config, engine_clock)?;
            limits.apply(&mut engine);
            engine.set_expression_store(Box::new(images));
            engine.set_package_files(Box::new(crate::bots::AttachmentPackages(packages)));
            if let Some(ice) = ice {
                engine.set_ice_credentials(ice);
            }
            if let Some(s) = sources {
                engine.set_source_verifier(Box::new(s));
            }
            Ok(engine)
        })
    }

    /// [`Host::start`] with another [`Core`] (built on the engine thread by `open`) and clock.
    /// A test seam: production code uses [`Host::start`].
    ///
    /// # Errors
    /// As [`Host::start`].
    #[doc(hidden)]
    pub fn start_with<C, F>(
        config: HostConfig,
        clock: Arc<dyn Clock>,
        open: F,
    ) -> Result<Self, HostError>
    where
        C: Core,
        F: FnOnce() -> Result<C, HostError> + Send + 'static,
    {
        // With no SMP server named, the client uses its presets: the official SimpleX servers.
        let relays = config.relays();
        Self::start_on(config, clock, open, move |mut builder| {
            for relay in relays {
                builder = builder.relay(relay);
            }
            builder.start()
        })
    }
}
