//! `zaun-host`: the Zaun community engine over SimpleX (`simplex-client`), AGPL-3.0-only.
//!
//! Two consumers run the same code (ADR-0012):
//! - the `zaun-host` daemon binary (a VPS or a Raspberry Pi, behind NAT, no open ports);
//! - `zaun-app`'s "host from my device" mode, which embeds [`Host`] with a separate
//!   `simplex-client` store.
//!
//! ```no_run
//! # fn main() -> Result<(), zaun_host::HostError> {
//! use zaun_host::{Host, HostConfig, Passphrase, keyfile};
//! let key = keyfile::load("/var/lib/zaun-host/host.key".as_ref())?;
//! let passphrase = Passphrase::from_env_or_file("/var/lib/zaun-host/simplex.key".as_ref())?;
//! let smp = vec!["smp://<fingerprint>@smp.example.org".to_owned()];
//! let host = Host::start(HostConfig::new("/var/lib/zaun-host", key, passphrase, smp))?;
//! println!("host id {}", host.host_id().to_b64());
//! let _link = host.address(); // share with owners and members; never logged
//! host.stop();
//! # Ok(()) }
//! ```
//!
//! Threads, not async (ADR-0002): see [`runtime`]. The SimpleX adapter and its prototype
//! limitations (ADR-0003): see [`transport`].

pub mod bots;
pub mod budget;
pub mod bundle;
pub mod cli;
pub mod config;
pub mod control;
pub mod dev;
mod error;
pub mod files;
mod host;
pub mod keys;
pub mod layout;
pub mod lock;
pub mod log;
mod prelude;
pub mod registry;
pub mod runtime;
pub mod transport;
mod turn;
pub mod update;

pub use error::HostError;
pub use host::{DEFAULT_DISPLAY_NAME, Host, HostCloser, HostConfig};
pub use keys::passphrase::Passphrase;
pub use keys::{keyfile, passphrase, private_file, secret_file};
