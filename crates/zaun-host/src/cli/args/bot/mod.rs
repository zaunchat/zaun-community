//! `zaun-host bot <install|list|info|update|grant|enable|disable|remove|logs|search|registry> …`.

mod build;
mod parse;
mod registry;
mod values;

pub(super) use parse::parse;
