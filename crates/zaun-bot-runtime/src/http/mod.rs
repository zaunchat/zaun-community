//! Outbound HTTPS for bots (ADR-0019 §2): only to granted hosts, only to public addresses,
//! connecting to the very addresses that were checked, with no redirects.

pub mod addr;
mod config;
mod error;
mod range;
mod request;
mod stream;
mod target;

pub use config::HttpConfig;
pub use error::HttpError;
pub use range::{HttpSource, http_source};
pub use request::{Request, Response, fetch};
pub use stream::open_stream;
pub(crate) use target::{Target, agent};
