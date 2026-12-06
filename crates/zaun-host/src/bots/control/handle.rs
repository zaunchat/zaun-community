//! [`BotControl`] for [`EngineBotControl`]: one operator request, one answer.

use serde_json::{Value, json};
use zaun_community_engine::OperatorBotOp;
use zaun_community_protocol::command::bot::Configure;

use super::engine::{EngineBotControl, refuse};
use super::names;
use super::obtain::with_extra;
use crate::control::{BotControl, BotRequest};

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
                    with_extra(answer, got.extra)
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
                            self.update_from_file(&community, c, &bot, &source, sha3)?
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
