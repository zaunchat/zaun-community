//! [`BotControl`] for [`EngineBotControl`]: one operator request, one answer.

use serde_json::{Value, json};
use zaun_community_engine::OperatorBotOp;
use zaun_community_protocol::command::bot::Configure;

use super::engine::{EngineBotControl, refuse};
use super::names;
use crate::control::{BotControl, BotRequest};

impl BotControl for EngineBotControl {
    fn handle(&self, request: BotRequest) -> Value {
        let result = (|| -> Result<Value, Value> {
            Ok(match request {
                BotRequest::Inspect { source } => self.inspect(&source),
                BotRequest::Install {
                    community,
                    source,
                    grant,
                } => {
                    let (c, _) = self.ids(&community, None)?;
                    let package = self.package(&source)?;
                    let grants = grant
                        .map(|n| names::choice(&n))
                        .transpose()
                        .map_err(refuse)?;
                    self.run(
                        c,
                        OperatorBotOp::Install {
                            package,
                            grants,
                            role_position: None,
                        },
                    )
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
                    bot: Some(bot),
                    source: Some(source),
                } => {
                    let (c, b) = self.ids(&community, Some(&bot))?;
                    let package = self.package(&source)?;
                    self.run(
                        c,
                        OperatorBotOp::Update {
                            bot: b.ok_or_else(|| refuse("bot"))?,
                            package,
                        },
                    )
                }
                BotRequest::Update { .. } => {
                    refuse("give the bot and the new package's path (update checks are planned)")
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
