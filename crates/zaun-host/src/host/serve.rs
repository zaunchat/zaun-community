//! [`Host::start_on`]: the store lock, the engine thread, the SimpleX client and the threads
//! between them.

use std::sync::Arc;

use simplex_client::{Client, ClientBuilder};
use zaun_community_engine::clock::Clock;
use zaun_community_protocol::crypto::host_id;

use super::bots::start_bots;
use super::config::HostConfig;
use super::start::Host;
use crate::prelude::*;
use crate::runtime::{Core, Pipeline};
use crate::transport::SimplexTransport;

impl Host {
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
                // A fetch a restart cut short left a partial file; the engine ended its keep.
                files.clear_fetches();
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
}
/// How the log names the SMP servers: their count, or the presets when none is named.
fn smp_summary(servers: &[String]) -> String {
    if servers.is_empty() {
        "the official SimpleX SMP servers (presets)".to_owned()
    } else {
        format!("{} SMP server(s)", servers.len())
    }
}
