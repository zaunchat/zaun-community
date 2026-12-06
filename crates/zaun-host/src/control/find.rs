//! [`Find`] and [`PackageArg`]: how `inspect`, `install` and `update` name a package.

use serde::{Deserialize, Serialize};

/// How `inspect` and `install` find a package.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Find {
    /// The registry to resolve an app id through (`--registry`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
    /// Take the newest pre-release (`--prerelease`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prerelease: bool,
    /// The `SHA3-256` (hex) a file or URL must have (`--sha3`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha3: Option<String>,
    /// The operator confirmed installing a yanked version they named.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yank_confirmed: bool,
}

/// What a package argument names (`integration.md` section 3): `https://…` is a URL, an
/// argument with a `/` or ending in `.zbot` is a file, anything else is `APP_ID[@VERSION]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageArg {
    /// Downloaded by the host.
    Url(String),
    /// Read by the host.
    File(String),
    /// Resolved through a registry.
    App {
        /// The app id.
        app_id: String,
        /// The version after `@`.
        version: Option<String>,
    },
}

impl PackageArg {
    /// Classifies `arg`.
    #[must_use]
    pub fn parse(arg: &str) -> Self {
        if arg.contains("://") {
            Self::Url(arg.to_owned())
        } else if arg.contains('/') || arg.ends_with(".zbot") {
            Self::File(arg.to_owned())
        } else {
            let (app_id, version) = match arg.split_once('@') {
                Some((a, v)) => (a.to_owned(), Some(v.to_owned())),
                None => (arg.to_owned(), None),
            };
            Self::App { app_id, version }
        }
    }
}
