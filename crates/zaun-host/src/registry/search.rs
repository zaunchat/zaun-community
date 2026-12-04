//! `zaun-host bot search` (`integration.md` section 3): bots from the verified catalogs.

use serde::Serialize;
use zaun_community_protocol::command::object::SourceKind;

use super::client::{RegistryClient, say};
use super::release;

/// Most bots one search answers with, so the answer fits the control socket's line.
pub const SEARCH_MAX: usize = 200;

/// One bot found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    /// Its app id.
    pub app_id: String,
    /// The newest release's name.
    pub name: String,
    /// The newest stable version (or pre-release, when there is no stable one).
    pub version: String,
    /// The registry that lists it.
    pub registry: String,
    /// The mark that registry's key gives.
    pub mark: SourceKind,
    /// Advisories covering that version.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub advisories: Vec<String>,
}

/// The answer: the bots, and warnings (expired catalogs, registries that failed, skipped
/// built-in registries).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Results {
    /// Bots whose app id, name or summary contains the query, at most [`SEARCH_MAX`].
    pub bots: Vec<Found>,
    /// What the operator should know.
    pub warnings: Vec<String>,
}

/// Searches every registry, or only `registry`. An empty query lists every bot.
///
/// # Errors
/// An unknown `registry`.
pub fn search(
    client: &RegistryClient,
    registry: Option<&str>,
    query: &str,
) -> Result<Results, String> {
    let list = match registry {
        Some(name) => vec![client.registries.by_name(name)?],
        None => client.registries.list().iter().collect(),
    };
    let mut out = Results {
        warnings: client.registries.notes().to_vec(),
        ..Results::default()
    };
    let q = query.to_lowercase();
    for r in list {
        let c = match client.catalog(r) {
            Ok(c) => c,
            Err(e) => {
                out.warnings.push(e);
                continue;
            }
        };
        if let Err(d) = c.installable() {
            out.warnings
                .push(format!("registry \"{}\": {}", r.name, say(&d)));
        }
        for bot in &c.catalog.bots {
            let Some(rel) = bot
                .latest
                .stable
                .as_ref()
                .or(bot.latest.prerelease.as_ref())
            else {
                continue;
            };
            let name = rel.manifest.manifest().name.clone();
            let hit = [bot.app_id.as_str(), &name, bot.listing.summary.as_str()]
                .iter()
                .any(|t| t.to_lowercase().contains(&q));
            if !hit {
                continue;
            }
            if out.bots.len() == SEARCH_MAX {
                out.warnings.push(format!(
                    "only the first {SEARCH_MAX} bots are shown; narrow the query"
                ));
                return Ok(out);
            }
            out.bots.push(Found {
                app_id: bot.app_id.to_string(),
                name,
                version: rel.version.to_string(),
                registry: r.name.clone(),
                mark: client.registries.kind(&r.id),
                advisories: release::advisories(&c, &bot.app_id, &rel.version),
            });
        }
    }
    Ok(out)
}
