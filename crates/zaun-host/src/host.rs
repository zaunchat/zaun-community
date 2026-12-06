//! [`Host`]: the engine over SimpleX, for the daemon and for "host from my device" (ADR-0012).

use std::sync::Arc;

use simplex_client::{Client, ClientBuilder};

use zaun_community_engine::clock::{Clock, SystemClock};
use zaun_community_engine::{Engine, HostKeys, IceCredentialSource};
use zaun_community_protocol::crypto::host_id;
use zaun_community_protocol::ids::HostId;
use zaun_community_protocol::keys::PublicKey;

use crate::error::HostError;
use crate::files::Files;
use crate::host_config::HostConfig;
use crate::ice_credentials::CredentialsFile;
use crate::lock::StoreLock;
use crate::log::Logger;
use crate::runtime::{Core, LocalLink, Pipeline};
use crate::transport::SimplexTransport;
use crate::turn_rest::TurnRest;

/// A running community host: the engine, its SimpleX client and the threads between them.
/// Embedded and standalone hosts run this same type with the same engine.
#[derive(Debug)]
pub struct Host {
    transport: Arc<SimplexTransport>,
    pipeline: Pipeline,
    address: String,
    host_id: HostId,
    public_key: PublicKey,
    log: Logger,
    stopped: bool,
    /// Hosted bots (ADR-0019), when `[bots] enabled`.
    bots: Option<crate::bots::Bots>,
    _lock: StoreLock,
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
        let engine_clock = Arc::clone(&clock);
        let packages = Files::new(&config.simplex_dir);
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
                let seen = crate::layout::Layout::new(config.data_dir.clone()).registry_seen();
                crate::registry::OfflineSources::new(r, &seen, Some(log))
            });
        Self::start_with(config, clock, move || {
            // Opened here, once the data directory exists and the store lock is held: the
            // first start of a host made before `secret.key` writes it.
            let keys = HostKeys {
                host: host_key,
                secret: crate::secret_file::load_or_create(&secret_file)?,
            };
            let mut engine = Engine::open(&db, keys, engine_config, engine_clock)?;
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

    /// [`Host::start_with`], the client started by `client` from the host's builder (for a
    /// test, `ClientBuilder::start_in_memory`). A test seam.
    ///
    /// # Errors
    /// As [`Host::start`].
    #[doc(hidden)]
    pub fn start_on<C, F, S>(
        config: HostConfig,
        clock: Arc<dyn Clock>,
        open: F,
        client: S,
    ) -> Result<Self, HostError>
    where
        C: Core,
        F: FnOnce() -> Result<C, HostError> + Send + 'static,
        S: FnOnce(ClientBuilder) -> simplex_client::Result<Client>,
    {
        config.validate()?;
        let log = Logger::new(config.log_level);
        std::fs::create_dir_all(&config.data_dir).map_err(|source| HostError::Io {
            path: config.data_dir.clone(),
            source,
        })?;
        let lock = StoreLock::acquire(&config.simplex_dir)?;
        let public_key = config.host_key.public_key();
        let host_id = host_id(&public_key);
        let mut pipeline = Pipeline::start_engine(open, Arc::clone(&clock), log)?;
        let builder = SimplexTransport::builder(
            &config.simplex_dir,
            &config.display_name,
            &config.passphrase,
            log,
        );
        let started = SimplexTransport::started(client(builder));
        let transport = match started {
            Ok(t) => Arc::new(t),
            Err(e) => {
                pipeline.stop_engine();
                return Err(e.into());
            }
        };
        let attached = transport
            .address()
            .map_err(HostError::from)
            .and_then(|address| {
                let events = transport.events();
                let port = Arc::clone(&transport);
                let files = Arc::new(Files::new(&config.simplex_dir));
                pipeline.attach(port, events, files, config.max_connections, log)?;
                Ok(address)
            });
        let address = match attached {
            Ok(a) => a,
            Err(e) => {
                pipeline.stop_engine();
                transport.close();
                pipeline.join_reader();
                return Err(e);
            }
        };
        log.info(format_args!(
            "host {} serving on {}, max {} connections, attachments {}, voice {}",
            host_id.to_b64(),
            smp_summary(&config.smp_servers),
            config.max_connections,
            match config.engine_config().attachments {
                Some(a) => format!("on (up to {} MiB each)", a.max_bytes >> 20),
                None if config.attachments.is_some() => "off (no file server)".to_owned(),
                None => "off".to_owned(),
            },
            match &config.voice {
                Some(v) => format!(
                    "on (mesh of {}, ice {})",
                    v.mesh_max,
                    format!("{:?}", v.policy()).to_lowercase()
                ),
                None => "off".to_owned(),
            },
        ));
        let bots = if config.bots.enabled {
            match start_bots(&config, &pipeline, Arc::clone(&clock), log) {
                Ok(b) => b,
                Err(e) => {
                    log.warn(format_args!("bots off: {e}"));
                    None
                }
            }
        } else {
            None
        };
        Ok(Self {
            transport,
            pipeline,
            address,
            host_id,
            public_key,
            log,
            stopped: false,
            bots,
            _lock: lock,
        })
    }

    /// The SimpleX address members and owners connect to. Share it deliberately; the host
    /// never logs it.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// The host id (`SHA3-256` of the host public key), for owners creating a delegation.
    #[must_use]
    pub const fn host_id(&self) -> HostId {
        self.host_id
    }

    /// The host's composite public key, for owners creating a delegation.
    #[must_use]
    pub const fn public_key(&self) -> &PublicKey {
        &self.public_key
    }

    /// The link a local transport (the hosted-bot runtime, ADR-0019) uses: `bot:` connections
    /// feed the engine through it and get their output on it, never over SimpleX. `None`
    /// after [`Host::shutdown`].
    #[must_use]
    pub fn local_link(&self) -> Option<LocalLink> {
        if self.stopped {
            return None;
        }
        self.pipeline.local_link()
    }

    /// Hosted bots' recent log lines, while bots run.
    #[must_use]
    pub fn bot_logs(&self) -> Option<Arc<crate::bots::BotLogs>> {
        self.bots.as_ref().map(crate::bots::Bots::logs)
    }

    /// The engine's admin queue, for the operator's bot commands (`zaun-host bot …`). `None`
    /// after [`Host::shutdown`].
    #[must_use]
    pub fn bot_admin(&self) -> Option<crossbeam_channel::Sender<crate::runtime::AdminJob>> {
        if self.stopped {
            return None;
        }
        self.pipeline.admin()
    }

    /// Blocks until the SimpleX client stops on its own (its engine exited), then shuts down.
    pub fn wait(&mut self) {
        self.pipeline.join_reader();
        self.shutdown();
    }

    /// Stops cleanly: the engine finishes the event in hand, every effect already produced is
    /// handed to the client, then the client closes and saves its store. Idempotent. Events
    /// still queued are not processed; members retry them (request ids, cursors).
    pub fn shutdown(&mut self) {
        if std::mem::replace(&mut self.stopped, true) {
            return;
        }
        // Bots first: their calls go through the engine, which stops next.
        drop(self.bots.take());
        self.pipeline.stop_engine();
        self.transport.close();
        self.pipeline.join_reader();
        self.log.info(format_args!("host stopped"));
    }

    /// [`Host::shutdown`], consuming the host.
    pub fn stop(mut self) {
        self.shutdown();
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// How the log names the SMP servers: their count, or the presets when none is named.
fn smp_summary(servers: &[String]) -> String {
    if servers.is_empty() {
        "the official SimpleX SMP servers (presets)".to_owned()
    } else {
        format!("{} SMP server(s)", servers.len())
    }
}

/// Starts the hosted-bot bridge on the local link and asks the engine for its bots.
fn start_bots(
    config: &HostConfig,
    pipeline: &Pipeline,
    clock: Arc<dyn Clock>,
    log: Logger,
) -> Result<Option<crate::bots::Bots>, HostError> {
    use crate::runtime::AdminJob;
    let (Some(link), Some(admin)) = (pipeline.local_link(), pipeline.admin()) else {
        return Ok(None);
    };
    let dir = config.data_dir.join("bots");
    let runtime = zaun_bot_runtime::RuntimeConfig {
        cache_dir: Some(dir.join("cache")),
        storage_dir: dir,
        http: zaun_bot_runtime::HttpConfig {
            proxy: config.bots.http_proxy.clone(),
            ..zaun_bot_runtime::HttpConfig::default()
        },
    };
    let crash_tx = admin.clone();
    let setup = crate::bots::BotsSetup {
        link,
        runtime,
        host_key: config.host_key.public_key(),
        files: Arc::new(Files::new(&config.simplex_dir)),
        clock,
        voice_direct: config.bots.voice_direct,
        crashed: Box::new(move |bot| drop(crash_tx.send(AdminJob::Crashed(bot)))),
    };
    let bots = crate::bots::Bots::start(setup, log)?;
    drop(admin.send(AdminJob::LoadHosted));
    Ok(Some(bots))
}
