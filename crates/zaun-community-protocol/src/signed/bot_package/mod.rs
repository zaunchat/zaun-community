//! `BotPackage` (ctx `zaun/v1/bot-package`, specification §4.9, ADR-0019): the signed header
//! of a bot package. It names the bot, its version and publisher, the WIT world it targets,
//! and the `SHA3-256` of the manifest and the component, so the publisher's signature covers
//! the whole `.zbot` file.

mod container;
mod header;
mod rules;

pub use container::{
    PACKAGE_MAGIC, PACKAGE_VERSION, PackageError, ParsedPackage, VerifiedPackage, parse_package,
    verify_package, write_package, write_unsigned_package,
};
pub use header::{APP_ID_MAX, BotPackage, PACKAGE_FORMAT, VERSION_MAX, WORLD_MAX};
pub use rules::{
    REVIEW_WORLDS, SUPPORTED_WORLDS, compare_versions, host_runs, reviews, runs_on, valid_app_id,
    valid_version, valid_world, world_line,
};
