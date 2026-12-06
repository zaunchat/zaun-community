//! `zaun-host bot <install|list|info|update|grant|enable|disable|remove|logs> …`.

mod build;
mod parse;
mod values;

pub(super) use parse::parse;
