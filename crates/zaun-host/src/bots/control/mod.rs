//! `zaun-host bot …` against the running engine: the control socket's requests become
//! operator jobs on the engine thread (ADR-0019).

mod engine;
mod grant;
mod handle;
mod names;
mod obtain;
mod updates;

pub use engine::EngineBotControl;
