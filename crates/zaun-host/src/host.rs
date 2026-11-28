//! [`Host`]: the engine over SimpleX, for the daemon and for "host from my device" (ADR-0012).

use std::sync::Arc;

use simplex_client::{Client, ClientBuilder};

use zaun_community_engine::Engine;
use zaun_community_engine::clock::{Clock, SystemClock};
use zaun_community_protocol::crypto::host_id;
use zaun_community_protocol::ids::HostId;
use zaun_community_protocol::keys::PublicKey;

use crate::error::HostError;
use crate::files::Files;
use crate::host_config::HostConfig;
use crate::lock::StoreLock;
use crate::log::Logger;
use crate::runtime::{Core, Pipeline};
use crate::transport::SimplexTransport;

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
    _lock: StoreLock,
}

impl Host {
    /// Opens `<data_dir>/host.db`, starts the SimpleX client on its own store, makes (or
    /// reuses) the host's address and starts serving.
    ///
    /// # Errors
    /// [`HostError`] when the configuration is unusable, another host holds the store, the
    /// engine does not open, or the client cannot start or reach a relay.
    pub fn start(config: HostConfig) -> Result<Self, HostError> {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let db = config.data_dir.join("host.db");
        let key = config.host_key.clone();
        let engine_config = config.engine_config();
        let engine_clock = Arc::clone(&clock);
        Self::start_with(config, clock, move || {
            Ok(Engine::open(&db, key, engine_config, engine_clock)?)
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
        let mut pipeline = Pipeline::start_engine(open, clock, log)?;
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
        Ok(Self {
            transport,
            pipeline,
            address,
            host_id,
            public_key,
            log,
            stopped: false,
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
