//! `zaun-host bot …` against the running engine: the control socket's requests become
//! operator jobs on the engine thread (ADR-0019).

mod names;
mod obtain;
mod updates;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{Sender, bounded};
use serde_json::{Value, json};
use zaun_community_engine::OperatorBotOp;
use zaun_community_engine::bot_policy::BotPolicy;
use zaun_community_protocol::command::bot::Configure;
use zaun_community_protocol::command::object::Grants;
use zaun_community_protocol::ids::{BotId, CommunityId};
use zaun_community_protocol::signed::{SUPPORTED_WORLDS, parse_package, verify_package};

use crate::control::{BotControl, BotRequest};
use crate::registry::RegistryClient;
use crate::runtime::AdminJob;

/// How long the operator waits for the engine.
pub(super) const ANSWER_WAIT: Duration = Duration::from_secs(60);

/// The control socket's handler while bots are on.
#[derive(Debug)]
pub struct EngineBotControl {
    /// The engine's admin queue.
    pub admin: Sender<AdminJob>,
    /// `[bots] allow_unsigned`, for `inspect`.
    pub allow_unsigned: bool,
    /// Bots' recent log lines.
    pub logs: Option<Arc<super::BotLogs>>,
    /// The registries, for `search`, installs by app id and updates.
    pub registry: Option<Arc<RegistryClient>>,
    /// The engine's bot policy, for what an update asks beyond a bot's grants.
    pub policy: BotPolicy,
    /// The last package downloaded, so `install` after `inspect` downloads it once.
    last: Mutex<Option<(String, Vec<u8>)>>,
}

pub(super) fn refuse(msg: impl std::fmt::Display) -> Value {
    json!({ "error": msg.to_string() })
}

/// The engine's refusal with its details (`field`, `reason`, ...), so the operator sees what
/// was wrong, not only "malformed request".
fn engine_refusal(e: &zaun_community_protocol::envelope::ErrorBody) -> String {
    let mut text = format!("{:?}: {}", e.code, e.message);
    if let Ok(Value::Object(extras)) = serde_json::to_value(&e.extras) {
        let details: Vec<String> = extras
            .iter()
            .filter(|(_, v)| !v.is_null())
            .map(|(k, v)| match v {
                Value::String(s) => format!("{k} {s}"),
                other => format!("{k} {other}"),
            })
            .collect();
        if !details.is_empty() {
            text = format!("{text} ({})", details.join(", "));
        }
    }
    text
}

impl EngineBotControl {
    /// A handler on the engine's admin queue.
    #[must_use]
    pub fn new(
        admin: Sender<AdminJob>,
        allow_unsigned: bool,
        logs: Option<Arc<super::BotLogs>>,
        registry: Option<Arc<RegistryClient>>,
        policy: BotPolicy,
    ) -> Self {
        Self {
            admin,
            allow_unsigned,
            logs,
            registry,
            policy,
            last: Mutex::new(None),
        }
    }

    /// Checks package bytes here first, so a broken one is refused with the exact reason (the
    /// engine answers only `BAD_REQUEST package`).
    pub(super) fn package(&self, bytes: Vec<u8>) -> Result<Vec<u8>, Value> {
        let verified = parse_package(&bytes)
            .and_then(|p| verify_package(p, self.allow_unsigned))
            .map_err(|e| refuse(format!("not a valid package: {e}")))?;
        let world = &verified.header.world;
        if !SUPPORTED_WORLDS.contains(&world.as_str()) {
            return Err(refuse(format!(
                "the package is built for {world}; this host runs {}",
                SUPPORTED_WORLDS.join(" and ")
            )));
        }
        Ok(bytes)
    }

    /// The community, and the bot named by its base64url id or its `app_id`.
    fn ids(
        &self,
        community: &str,
        bot: Option<&str>,
    ) -> Result<(CommunityId, Option<BotId>), Value> {
        let c = CommunityId::from_b64(community).map_err(|_| refuse("not a community id"))?;
        let Some(name) = bot else {
            return Ok((c, None));
        };
        if let Ok(b) = BotId::from_b64(name) {
            return Ok((c, Some(b)));
        }
        let list = self.run(c, OperatorBotOp::List);
        if list.get("error").is_some() {
            return Err(list);
        }
        let cards = list
            .get("bots")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        cards
            .iter()
            .find(|card| card.get("app_id").and_then(Value::as_str) == Some(name))
            .and_then(|card| card.get("bot_id").and_then(Value::as_str))
            .and_then(|id| BotId::from_b64(id).ok())
            .map(|b| (c, Some(b)))
            .ok_or_else(|| refuse(format!("no bot {name:?} (give its id or app_id)")))
    }

    pub(super) fn run(&self, community: CommunityId, op: OperatorBotOp) -> Value {
        let (reply, answer) = bounded(1);
        if self
            .admin
            .send(AdminJob::Operator {
                community,
                op: Box::new(op),
                reply,
            })
            .is_err()
        {
            return refuse("the host is stopping");
        }
        match answer.recv_timeout(ANSWER_WAIT) {
            Ok(Ok(v)) => v,
            Ok(Err(e)) => refuse(engine_refusal(&e)),
            Err(_) => refuse("no answer from the engine"),
        }
    }

    fn inspect(&self, source: &str, find: &crate::control::Find) -> Value {
        let got = match self.obtain(source, find) {
            Ok(g) => g,
            Err(e) => return e,
        };
        let bytes = got.bytes;
        let sha3 = zaun_community_protocol::crypto::content_hash(&bytes);
        let verified = parse_package(&bytes).and_then(|p| verify_package(p, self.allow_unsigned));
        match verified {
            Ok(v) => obtain::with_extra(
                json!({
                    "manifest": serde_json::from_slice::<Value>(&v.manifest).unwrap_or(Value::Null),
                    "publisher": v.publisher.map(|p| p.to_b64()),
                    "signed": v.signed(),
                    "sha3": zaun_community_protocol::b64::encode(&sha3),
                }),
                got.extra,
            ),
            Err(e) => refuse(format!("not a valid package: {e}")),
        }
    }

    fn grant(
        &self,
        c: CommunityId,
        bot: BotId,
        permissions: Option<&str>,
        caps: &[String],
    ) -> Value {
        let card = self.run(c, OperatorBotOp::Info(bot));
        if card.get("error").is_some() {
            return card;
        }
        let current: Grants = match serde_json::from_value(json!({
            "permissions": card.get("permissions"), "capabilities": card.get("capabilities")
        })) {
            Ok(g) => g,
            Err(e) => return refuse(e),
        };
        let permissions = match permissions {
            Some(p) => match p.parse::<u64>() {
                Ok(bits) => zaun_community_protocol::bits::Permissions::from_bits_retain(bits),
                Err(_) => return refuse("permissions is a decimal number"),
            },
            None => current.permissions,
        };
        let capabilities = if caps.is_empty() {
            current.capabilities
        } else {
            match names::capabilities(caps) {
                Ok(c) => c,
                Err(e) => return refuse(e),
            }
        };
        self.run(
            c,
            OperatorBotOp::Grant {
                bot,
                grants: Grants {
                    permissions,
                    capabilities,
                },
            },
        )
    }
}

impl BotControl for EngineBotControl {
    fn handle(&self, request: BotRequest) -> Value {
        let result = (|| -> Result<Value, Value> {
            Ok(match request {
                BotRequest::Inspect { source, find } => self.inspect(&source, &find),
                BotRequest::Install {
                    community,
                    source,
                    grant,
                    find,
                } => {
                    let (c, _) = self.ids(&community, None)?;
                    let grants = grant
                        .map(|n| names::choice(&n))
                        .transpose()
                        .map_err(refuse)?;
                    let got = self.obtain(&source, &find)?;
                    let package = self.package(got.bytes)?;
                    self.forget();
                    let answer = self.run(
                        c,
                        OperatorBotOp::Install {
                            package,
                            source: Some(got.source),
                            grants,
                            role_position: None,
                        },
                    );
                    obtain::with_extra(answer, got.extra)
                }
                BotRequest::Search { registry, query } => {
                    let client = self
                        .registry
                        .as_deref()
                        .ok_or_else(|| refuse("registries are not available on this host"))?;
                    let found =
                        crate::registry::search::search(client, registry.as_deref(), &query)
                            .map_err(refuse)?;
                    serde_json::to_value(found).map_err(refuse)?
                }
                BotRequest::List { community: Some(c) } => {
                    self.run(self.ids(&c, None)?.0, OperatorBotOp::List)
                }
                BotRequest::List { community: None } => refuse("name the community (--community)"),
                BotRequest::Info { community, bot } => {
                    let (c, b) = self.ids(&community, Some(&bot))?;
                    self.run(c, OperatorBotOp::Info(b.ok_or_else(|| refuse("bot"))?))
                }
                BotRequest::Update {
                    community,
                    bot,
                    source,
                    check,
                    sha3,
                } => {
                    let (c, _) = self.ids(&community, None)?;
                    match (check, bot, source) {
                        (true, bot, None) => self.update_check(c, bot.as_deref())?,
                        (true, _, Some(_)) => refuse("--check takes no package"),
                        (false, Some(bot), Some(source)) => {
                            let (_, b) = self.ids(&community, Some(&bot))?;
                            let find = crate::control::Find {
                                sha3,
                                ..crate::control::Find::default()
                            };
                            if matches!(
                                crate::control::PackageArg::parse(&source),
                                crate::control::PackageArg::App { .. }
                            ) {
                                return Err(refuse(
                                    "bot update takes a file or URL; without one it uses the bot's registry",
                                ));
                            }
                            let got = self.obtain(&source, &find)?;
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
                            obtain::with_extra(answer, got.extra)
                        }
                        (false, bot, None) => self.update_from_registry(c, bot.as_deref())?,
                        (false, None, Some(_)) => refuse("bot update --all takes no package"),
                    }
                }
                BotRequest::Grant {
                    community,
                    bot,
                    permissions,
                    capabilities,
                } => {
                    let (c, b) = self.ids(&community, Some(&bot))?;
                    self.grant(
                        c,
                        b.ok_or_else(|| refuse("bot"))?,
                        permissions.as_deref(),
                        &capabilities,
                    )
                }
                BotRequest::Enable { community, bot } => {
                    let (c, b) = self.ids(&community, Some(&bot))?;
                    self.run(c, OperatorBotOp::Enable(b.ok_or_else(|| refuse("bot"))?))
                }
                BotRequest::Disable { community, bot } => {
                    let (c, b) = self.ids(&community, Some(&bot))?;
                    self.run(c, OperatorBotOp::Disable(b.ok_or_else(|| refuse("bot"))?))
                }
                BotRequest::Remove { community, bot } => {
                    let (c, b) = self.ids(&community, Some(&bot))?;
                    self.run(
                        c,
                        OperatorBotOp::Remove {
                            bot: b.ok_or_else(|| refuse("bot"))?,
                            delete_data: true,
                        },
                    )
                }
                BotRequest::Config {
                    community,
                    bot,
                    set,
                    unset,
                } => {
                    let (c, b) = self.ids(&community, Some(&bot))?;
                    let mut body = Configure {
                        bot_id: b.ok_or_else(|| refuse("bot"))?,
                        set: std::collections::BTreeMap::new(),
                        unset,
                    };
                    for pair in set {
                        let (k, v) = pair
                            .split_once('=')
                            .ok_or_else(|| refuse("--set takes KEY=VALUE"))?;
                        body.set.insert(k.to_owned(), v.to_owned());
                    }
                    self.run(c, OperatorBotOp::Configure(body))
                }
                BotRequest::Logs {
                    community,
                    bot,
                    after,
                } => {
                    let (_, b) = self.ids(&community, Some(&bot))?;
                    let b = b.ok_or_else(|| refuse("bot"))?;
                    let Some(logs) = &self.logs else {
                        return Err(refuse("bots are not running"));
                    };
                    let (lines, next) = logs.after(&b.to_b64(), after);
                    json!({ "lines": lines, "next": next })
                }
            })
        })();
        result.unwrap_or_else(|e| e)
    }
}
