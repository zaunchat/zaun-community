//! `bot update --check`, `bot update` through a registry, and the periodic check's round
//! (`integration.md` section 2, "Update checks" and "Automatic updates").

use crossbeam_channel::bounded;
use serde_json::{Value, json};
use zaun_community_engine::{HostedBot, OperatorBotOp};
use zaun_community_protocol::ids::CommunityId;

use super::engine::{ANSWER_WAIT, EngineBotControl, refuse};
use crate::log::Logger;
use crate::registry::RegistryClient;
use crate::registry::check::{BotReport, check};
use crate::registry::resolve;
use crate::runtime::AdminJob;
use zaun_registry::spec::Sha3Hex;

impl EngineBotControl {
    /// Every hosted bot, with its card.
    ///
    /// # Errors
    /// The engine did not answer.
    pub fn hosted(&self) -> Result<Vec<HostedBot>, Value> {
        let (reply, answer) = bounded(1);
        self.admin
            .send(AdminJob::HostedCards { reply })
            .map_err(|_| refuse("the host is stopping"))?;
        answer
            .recv_timeout(ANSWER_WAIT)
            .map_err(|_| refuse("no answer from the engine"))
    }

    /// The hosted bots of community `c`, or only `bot` (its id or app id).
    fn bots_of(&self, c: CommunityId, bot: Option<&str>) -> Result<Vec<HostedBot>, Value> {
        let all: Vec<HostedBot> = self
            .hosted()?
            .into_iter()
            .filter(|b| b.community == c)
            .filter(|b| bot.is_none_or(|n| b.card.app_id == n || b.card.bot_id.to_b64() == n))
            .collect();
        if all.is_empty() && bot.is_some() {
            return Err(refuse("no such hosted bot (give its id or app_id)"));
        }
        Ok(all)
    }

    fn client_or_refuse(&self) -> Result<&RegistryClient, Value> {
        self.registry
            .as_deref()
            .ok_or_else(|| refuse("registries are not available on this host"))
    }

    /// `bot update --check`: what an update check finds; changes nothing.
    pub(super) fn update_check(&self, c: CommunityId, bot: Option<&str>) -> Result<Value, Value> {
        let client = self.client_or_refuse()?;
        let bots = self.bots_of(c, bot)?;
        let reports = check(client, &self.policy, &bots, true);
        Ok(json!({ "bots": reports, "notes": client.registries.notes() }))
    }

    /// Resolves `bot`'s update through its registry and applies it under the normal rules: a
    /// release asking for more waits in `pending_approval`. `checked` (the automatic round)
    /// is the release the check approved: the catalog is fetched again here, so anything else
    /// it now offers, or an advisory that now covers it, is not applied.
    pub(crate) fn apply(&self, bot: &HostedBot, checked: Option<&Sha3Hex>) -> Value {
        let client = match self.client_or_refuse() {
            Ok(c) => c,
            Err(e) => return e,
        };
        let got = match resolve::update(client, bot) {
            Ok(g) => g,
            Err(e) => return refuse(e),
        };
        if let Some(sha3) = checked
            && (got.release.sha3 != *sha3 || !got.advisories.is_empty())
        {
            return refuse(format!(
                "the catalog changed since the check ({} {} is not the release that was checked, \
                 or an advisory now covers it); the next check looks again",
                bot.card.app_id, got.release.version
            ));
        }
        let package = match self.package(got.package) {
            Ok(p) => p,
            Err(e) => return e,
        };
        let answer = self.run(
            bot.community,
            OperatorBotOp::Update {
                bot: bot.card.bot_id,
                package,
                source: Some(got.source),
            },
        );
        super::obtain::with_extra(
            answer,
            [
                ("registry".to_owned(), json!(got.registry)),
                ("advisories".to_owned(), json!(got.advisories)),
                ("notes".to_owned(), json!(got.notes)),
            ]
            .into_iter()
            .collect(),
        )
    }

    /// `bot update` without a package: one bot, or every bot of the community.
    pub(super) fn update_from_registry(
        &self,
        c: CommunityId,
        bot: Option<&str>,
    ) -> Result<Value, Value> {
        let bots = self.bots_of(c, bot)?;
        if bot.is_some() {
            return bots
                .first()
                .map(|b| self.apply(b, None))
                .ok_or_else(|| refuse("bot"));
        }
        let results: Vec<Value> = bots
            .iter()
            .map(|b| json!({ "app_id": b.card.app_id, "result": self.apply(b, None) }))
            .collect();
        Ok(json!({ "bots": results }))
    }

    /// One periodic round: checks every hosted bot, logs what it finds, and with `auto`
    /// applies the updates the automatic-update rules allow. `submitted` remembers updates already sent so
    /// a waiting one is not sent again every day.
    pub fn update_round(&self, auto: bool, submitted: &mut Vec<(String, String)>, log: Logger) {
        let (Some(client), Ok(bots)) = (self.registry.as_deref(), self.hosted()) else {
            return;
        };
        for note in client.registries.notes() {
            log.info(format_args!("{note}"));
        }
        let reports = check(client, &self.policy, &bots, false);
        for (bot, report) in bots.iter().zip(&reports) {
            log_report(report, log);
            if !auto || !auto_ok(client, bot, report) {
                continue;
            }
            let Some(sha3) = report
                .update
                .as_ref()
                .and_then(|u| u.release.as_ref())
                .map(|r| r.sha3.clone())
            else {
                continue;
            };
            let key = (report.bot_id.clone(), sha3.to_string());
            if submitted.contains(&key) {
                continue;
            }
            let answer = self.apply(bot, Some(&sha3));
            match crate::control::refusal(&answer) {
                Some(why) => log.warn(format_args!(
                    "{}: automatic update refused: {why}",
                    report.app_id
                )),
                None => {
                    let state = answer.get("state").and_then(Value::as_str).unwrap_or("?");
                    log.info(format_args!(
                        "{}: updated automatically ({state})",
                        report.app_id
                    ));
                    submitted.push(key);
                }
            }
        }
    }
}

/// Whether the automatic update may apply `report`'s release to `bot`: it comes from the
/// registry the bot was installed from (never one reached through `update_url`), no
/// advisory covers it, the key did not change, the catalog had nothing to note (expired, a
/// failed fetch), and it is not the update already waiting. The rest (expiry, yank, revoked
/// key, publisher key, version) is checked again when it is resolved.
fn auto_ok(client: &RegistryClient, bot: &HostedBot, report: &BotReport) -> bool {
    let Some(update) = &report.update else {
        return false;
    };
    let installed_from = bot
        .card
        .source
        .as_ref()
        .filter(|s| s.from_registry())
        .and_then(|s| s.registry_id)
        .and_then(|id| client.registries.by_id(&zaun_registry::spec::KeyId(id)));
    let from_registry =
        installed_from.is_some_and(|r| report.registry.as_deref() == Some(r.name.as_str()));
    let waiting = update
        .release
        .as_ref()
        .zip(bot.pending_sha3)
        .is_some_and(|(r, p)| r.sha3 == Sha3Hex::from_bytes(&p));
    from_registry
        && update.advisories.is_empty()
        && !update.key_changed
        && report.notes.is_empty()
        && !waiting
}

fn log_report(r: &BotReport, log: Logger) {
    if let Some(u) = &r.update {
        let more = if u.beyond_grants.is_empty() {
            "within its grants".to_owned()
        } else {
            format!("asks for more: {}", u.beyond_grants.join(", "))
        };
        log.info(format_args!(
            "{} {}: update {} available, {more}",
            r.app_id, r.version, u.version
        ));
    }
    for a in &r.advisories {
        log.warn(format_args!("{} {}: advisory {a}", r.app_id, r.version));
    }
    if let Some(y) = &r.yanked {
        log.warn(format_args!("{} {} was yanked: {y}", r.app_id, r.version));
    }
    if r.revoked_key {
        log.warn(format_args!(
            "{} {}: its signing key was revoked",
            r.app_id, r.version
        ));
    }
    for n in &r.notes {
        log.info(format_args!("{}: {n}", r.app_id));
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use serde_json::json;
    use zaun_community_engine::bot_policy::BotPolicy;
    use zaun_community_protocol::command::object::{BotSource, SourceKind};

    use super::auto_ok;
    use crate::registry::BuiltinKeys;
    use crate::registry::check::check;
    use crate::registry::test_kit::{NOW, Reg, client, hosted};

    #[test]
    fn only_the_registry_a_bot_came_from_updates_it_automatically() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/tmp/registry-tests/auto-ok");
        let _ = std::fs::remove_dir_all(&root);
        let reg = Reg::new(&root, "acme");
        let app = "org.acme.ping";
        let bot = reg.bot(app, &[("1.1.0", json!({})), ("1.0.0", json!({}))]);
        reg.publish(std::slice::from_ref(&bot), NOW, NOW, &json!({}));
        let c = client(
            &[&reg],
            BuiltinKeys::default(),
            &root.join("seen.json"),
            NOW,
        );
        let url = reg.config().url.to_string();
        let ours = Some(c.registries.source(&c.registries.list()[0]));
        // Installed from a registry this host no longer has; its update_url names acme.
        let gone = Some(BotSource {
            kind: SourceKind::ThirdParty,
            registry_id: Some(Reg::new(&root, "gone").key.id().0),
            registry_name: Some("gone".into()),
        });
        let bots = [
            hosted(app, "1.0.0", &reg.publisher, json!({}), ours, None),
            hosted(app, "1.0.0", &reg.publisher, json!({}), gone, Some(&url)),
            hosted(app, "1.0.0", &reg.publisher, json!({}), None, Some(&url)),
        ];
        let reports = check(&c, &BotPolicy::default(), &bots, false);
        assert!(reports.iter().all(|r| r.update.is_some()));
        assert!(auto_ok(&c, &bots[0], &reports[0]));
        assert!(
            !auto_ok(&c, &bots[1], &reports[1]),
            "found through update_url"
        );
        assert!(!auto_ok(&c, &bots[2], &reports[2]), "installed from a file");
        // The update already waiting is not sent again.
        let mut waiting = bots[0].clone();
        waiting.pending_sha3 = Some(zaun_community_protocol::crypto::content_hash(
            &bot.releases[0].1,
        ));
        assert!(!auto_ok(&c, &waiting, &reports[0]));
    }
}
