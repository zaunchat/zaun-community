//! The operator's `zaun-host bot …` commands, run as owner-equivalent transactions.

use serde_json::Value;
use zaun_community_protocol::command::bot::{Bots, GrantChoice};
use zaun_community_protocol::command::object::{BotSource, Empty, Grants};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::ids::{BotId, CommunityId};

use crate::Engine;
use crate::repo::{bots, communities};
use crate::service::{Ctx, EnvelopeInfo, ServiceError, SessionInfo, bots as svc};
use crate::transport::Effects;

/// A `zaun-host bot …` command, run as the host operator (owner-equivalent; `actor_id` null).
#[derive(Debug, Clone)]
pub enum OperatorBotOp {
    /// Install a `.zbot` file.
    Install {
        /// The whole file.
        package: Vec<u8>,
        /// Where it came from, as the host decided (absent: `direct`).
        source: Option<BotSource>,
        /// What to grant (absent: the manifest's request within the ceiling).
        grants: Option<GrantChoice>,
        /// Where the managed role goes.
        role_position: Option<u32>,
    },
    /// Update a bot to a newer package.
    Update {
        /// The bot.
        bot: BotId,
        /// The whole file.
        package: Vec<u8>,
        /// Where it came from, as the host decided (absent: `direct`).
        source: Option<BotSource>,
    },
    /// Replace a bot's grants.
    Grant {
        /// The bot.
        bot: BotId,
        /// The new effective grants.
        grants: Grants,
    },
    /// Start a bot again.
    Enable(BotId),
    /// Stop a bot.
    Disable(BotId),
    /// Remove a bot.
    Remove {
        /// The bot.
        bot: BotId,
        /// Also delete its packages.
        delete_data: bool,
    },
    /// Set or clear a bot's settings (`zaun-host bot config`); answers the values, secrets
    /// masked.
    Configure(zaun_community_protocol::command::bot::Configure),
    /// Every bot of the community, as owner cards.
    List,
    /// One bot's owner card.
    Info(BotId),
}

impl Engine {
    /// Runs an operator bot command on community `community`.
    pub fn operator_bot(
        &mut self,
        community: CommunityId,
        op: OperatorBotOp,
    ) -> (Result<Value, ErrorBody>, Effects) {
        let Some(policy) = self.host.bots.clone() else {
            return (
                Err(ErrorBody::unsupported_feature("bots")),
                Effects::default(),
            );
        };
        self.run_operator(community, move |ctx, c| {
            let owner = |r: &bots::BotRow| svc::card_for(r, Some(&policy), true);
            Ok(match op {
                OperatorBotOp::Install {
                    package,
                    source,
                    grants,
                    role_position,
                } => {
                    let p = svc::verify_package(package, policy.allow_unsigned)?;
                    to_json(&owner(&svc::install_package(
                        ctx,
                        &svc::Manager::Owner(c),
                        &policy,
                        p,
                        source.unwrap_or_else(BotSource::direct),
                        grants.as_ref(),
                        role_position,
                    )?))?
                }
                OperatorBotOp::Update {
                    bot,
                    package,
                    source,
                } => {
                    let row = svc::found(ctx, c, bot)?;
                    let p = svc::verify_package(package, policy.allow_unsigned)?;
                    let source = source.unwrap_or_else(BotSource::direct);
                    to_json(&owner(&svc::apply_update(ctx, c, &policy, row, p, source)?))?
                }
                OperatorBotOp::Grant { bot, grants } => {
                    let row = svc::found(ctx, c, bot)?;
                    to_json(&owner(&svc::apply_grant(ctx, c, &policy, row, grants)?))?
                }
                OperatorBotOp::Enable(bot) | OperatorBotOp::Disable(bot) => {
                    let on = matches!(op, OperatorBotOp::Enable(_));
                    let row = svc::found(ctx, c, bot)?;
                    to_json(&owner(&svc::switch(ctx, c, &policy, row, on)?))?
                }
                OperatorBotOp::Remove { bot, delete_data } => {
                    let row = svc::found(ctx, c, bot)?;
                    svc::remove_row(ctx, c, &row, delete_data)?;
                    to_json(&Empty {})?
                }
                OperatorBotOp::Configure(body) => {
                    let row = svc::found(ctx, c, body.bot_id)?;
                    to_json(&svc::apply_config(ctx, c, &row, &body)?)?
                }
                OperatorBotOp::List => to_json(&Bots {
                    bots: bots::list(ctx.tx, c)?.iter().map(owner).collect(),
                    worlds: svc::worlds(true),
                })?,
                OperatorBotOp::Info(bot) => to_json(&owner(&svc::found(ctx, c, bot)?))?,
            })
        })
    }

    /// One operator transaction on community `c`, then its events and controls.
    pub(crate) fn run_operator(
        &mut self,
        c: CommunityId,
        f: impl FnOnce(&mut Ctx<'_>, CommunityId) -> Result<Value, ServiceError>,
    ) -> (Result<Value, ErrorBody>, Effects) {
        let now = self.clock.now_ms();
        let mut out = Effects::default();
        let info = EnvelopeInfo {
            kind: "bot.operator".into(),
            request_id: None,
            community_id: Some(c),
            channel_id: None,
        };
        let session = SessionInfo {
            conn_id: 0,
            challenge: None,
            retried_hello: None,
            binding: None,
            held_pair: None,
            local: false,
        };
        let host = &self.host;
        let result = self.db.transaction(|tx| {
            if communities::get(tx, c)?.is_none() {
                return Err(ServiceError::Reply(ErrorBody::not_found()));
            }
            let mut ctx = Ctx::for_operator(tx, now, host, &info, &session, c);
            let value = f(&mut ctx, c)?;
            let (changes, live) = ctx.into_live();
            Ok((value, changes.controls, live))
        });
        let answer = match result {
            Ok((value, controls, live)) => {
                for l in &live {
                    self.push_live(l, now);
                }
                out.control.extend(controls);
                Ok(value)
            }
            Err(ServiceError::Reply(e)) => Err(e),
            Err(ServiceError::Internal(note)) => {
                self.note(format!("operator bot: {note}"));
                Err(ErrorBody::internal())
            }
        };
        self.drain_trash(&mut out);
        self.distribute(now, &mut out);
        (answer, out)
    }
}

fn to_json<T: serde::Serialize>(v: &T) -> Result<Value, ServiceError> {
    serde_json::to_value(v).map_err(|e| ServiceError::Internal(e.to_string()))
}
