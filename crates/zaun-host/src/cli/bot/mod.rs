//! `zaun-host bot …`: asks the running host over its control socket and prints the answer.

mod ask;
mod registry;
mod value_files;

pub(super) use ask::bot;
pub(super) use registry::registry;
pub(super) use value_files::with_value_files;
