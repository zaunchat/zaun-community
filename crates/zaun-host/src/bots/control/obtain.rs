//! Getting a package for `inspect`, `install` and `update`: from a file, an `https://` URL
//! or a registry release (`integration.md` sections 3 and 4).

use serde_json::{Map, Value, json};
use zaun_community_engine::OperatorBotOp;
use zaun_community_protocol::command::object::BotSource;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::CommunityId;
use zaun_registry::spec::Sha3Hex;

use super::engine::{EngineBotControl, refuse};
use crate::control::{Find, PackageArg};
use crate::registry::resolve::{self, Want};

/// A package and what the operator should see about it.
#[derive(Debug)]
pub(super) struct Got {
    /// The package bytes.
    pub bytes: Vec<u8>,
    /// The source to record.
    pub source: BotSource,
    /// `sha3_hex`, and for a registry release `registry`, `version`, `mark`, `advisories`.
    pub extra: Map<String, Value>,
}

/// The hex `SHA3-256` of `bytes`.
pub(super) fn sha3_hex(bytes: &[u8]) -> String {
    Sha3Hex::from_bytes(&content_hash(bytes)).to_string()
}

/// `Err` unless `bytes` has the `SHA3-256` the operator gave.
fn expect_sha3(bytes: &[u8], want: Option<&str>) -> Result<(), Value> {
    match want {
        Some(w) if !w.eq_ignore_ascii_case(&sha3_hex(bytes)) => Err(refuse(format!(
            "the package's SHA3-256 is {}, not the --sha3 given",
            sha3_hex(bytes)
        ))),
        _ => Ok(()),
    }
}

impl EngineBotControl {
    /// The registry client, or why there is none.
    fn client(&self) -> Result<&crate::registry::RegistryClient, Value> {
        self.registry
            .as_deref()
            .ok_or_else(|| refuse("registries are not available on this host"))
    }

    /// Reads, downloads or resolves `source`.
    pub(super) fn obtain(&self, source: &str, find: &Find) -> Result<Got, Value> {
        let mut extra = Map::new();
        let (bytes, source) = match PackageArg::parse(source) {
            PackageArg::File(path) => {
                let bytes = std::fs::read(&path).map_err(|e| refuse(format!("{path}: {e}")))?;
                (bytes, BotSource::direct())
            }
            PackageArg::Url(url) => {
                if !url.starts_with("https://") {
                    return Err(refuse("only https:// URLs are downloaded"));
                }
                let key = format!("url:{url}");
                let bytes = match self.cached(&key) {
                    Some(b) => b,
                    None => self.client()?.url_package(&url).map_err(refuse)?,
                };
                self.cache(key, &bytes);
                (bytes, BotSource::direct())
            }
            PackageArg::App { app_id, version } => {
                if find.sha3.is_some() {
                    return Err(refuse(
                        "--sha3 is for a file or URL; a registry release has its own",
                    ));
                }
                let want = Want {
                    app_id,
                    version,
                    registry: find.registry.clone(),
                    prerelease: find.prerelease,
                    yank_confirmed: find.yank_confirmed,
                };
                let cached = self.cached("registry");
                let got =
                    resolve::install(self.client()?, &want, cached.as_deref()).map_err(refuse)?;
                self.cache("registry".to_owned(), &got.package);
                extra.insert("registry".into(), json!(got.registry));
                extra.insert("version".into(), json!(got.release.version.to_string()));
                extra.insert("mark".into(), json!(got.source.kind));
                extra.insert("advisories".into(), json!(got.advisories));
                if !got.notes.is_empty() {
                    extra.insert("notes".into(), json!(got.notes));
                }
                if let Some(y) = &got.release.yanked {
                    extra.insert("yanked".into(), json!(y.to_string()));
                }
                (got.package, got.source)
            }
        };
        expect_sha3(&bytes, find.sha3.as_deref())?;
        extra.insert("sha3_hex".into(), json!(sha3_hex(&bytes)));
        Ok(Got {
            bytes,
            source,
            extra,
        })
    }

    fn cached(&self, key: &str) -> Option<Vec<u8>> {
        let slot = self.last.lock().ok()?;
        slot.as_ref()
            .filter(|(k, _)| k == key)
            .map(|(_, b)| b.clone())
    }

    /// `bot update <bot> <file or URL>`: the given package replaces bot `bot` of `c`.
    pub(super) fn update_from_file(
        &self,
        community: &str,
        c: CommunityId,
        bot: &str,
        source: &str,
        sha3: Option<String>,
    ) -> Result<Value, Value> {
        let (_, b) = self.ids(community, Some(bot))?;
        let find = Find {
            sha3,
            ..Find::default()
        };
        if matches!(PackageArg::parse(source), PackageArg::App { .. }) {
            return Err(refuse(
                "bot update takes a file or URL; without one it uses the bot's registry",
            ));
        }
        let got = self.obtain(source, &find)?;
        let package = self.package(got.bytes)?;
        self.forget();
        let answer = self.run(
            c,
            OperatorBotOp::Update {
                bot: b.ok_or_else(|| refuse("bot"))?,
                package,
                source: Some(got.source),
            },
        );
        Ok(with_extra(answer, got.extra))
    }

    /// Drops the kept package once it is installed.
    pub(super) fn forget(&self) {
        if let Ok(mut slot) = self.last.lock() {
            *slot = None;
        }
    }

    /// Keeps the last package downloaded, so `install` after `inspect` downloads it once.
    fn cache(&self, key: String, bytes: &[u8]) {
        if let Ok(mut slot) = self.last.lock() {
            *slot = Some((key, bytes.to_vec()));
        }
    }
}

/// `answer` (an object) with `extra`'s fields added.
pub(super) fn with_extra(mut answer: Value, extra: Map<String, Value>) -> Value {
    if let Value::Object(map) = &mut answer
        && map.get("error").is_none()
    {
        map.extend(extra);
    }
    answer
}
