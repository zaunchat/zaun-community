//! `zaun:bot/automod` (1.1.0) → `automod.rules.*` on the bot's connection: the engine checks
//! `MANAGE_COMMUNITY` and the rule limits as for any member (specification §8.17). Triggers
//! and actions are `{t, …}` objects on the wire.

use crate::prelude::*;

use crate::bindings::zaun::bot::automod::{
    AutomodAction, AutomodRule, AutomodRuleEdit, AutomodTrigger, Host, KeywordTrigger,
    LinksTrigger, NewAutomodRule,
};
use crate::convert::inbound::objects::ids;
use crate::link::host_error;

fn words(t: KeywordTrigger, kind: &str) -> Value {
    json!({ "t": kind, "keywords": t.keywords, "regex": t.regex, "allow": t.allow })
}

fn trigger_out(t: AutomodTrigger) -> Value {
    match t {
        AutomodTrigger::Keyword(k) => words(k, "keyword"),
        AutomodTrigger::MemberProfile(k) => words(k, "member_profile"),
        AutomodTrigger::MentionSpam(n) => json!({ "t": "mention_spam", "max_mentions": n }),
        AutomodTrigger::Links(l) => json!({ "t": "links", "domains": l.domains, "allow": l.allow }),
    }
}

fn action_out(a: AutomodAction) -> Value {
    match a {
        AutomodAction::Block(message) => {
            Value::from(Obj::new().set("t", "block").opt("message", message))
        }
        AutomodAction::Alert(channel_id) => json!({ "t": "alert", "channel_id": channel_id }),
        AutomodAction::Timeout(s) => json!({ "t": "timeout", "duration_s": s }),
    }
}

fn strings(v: &Value, key: &str) -> Vec<String> {
    ids(v, key)
}

fn trigger_in(v: &Value) -> AutomodTrigger {
    let words = || KeywordTrigger {
        keywords: strings(v, "keywords"),
        regex: strings(v, "regex"),
        allow: strings(v, "allow"),
    };
    match v.str_of("t").as_str() {
        "mention_spam" => {
            AutomodTrigger::MentionSpam(u32::try_from(v.u64_of("max_mentions")).unwrap_or(0))
        }
        "links" => AutomodTrigger::Links(LinksTrigger {
            domains: strings(v, "domains"),
            allow: strings(v, "allow"),
        }),
        "member_profile" => AutomodTrigger::MemberProfile(words()),
        _ => AutomodTrigger::Keyword(words()),
    }
}

fn action_in(v: &Value) -> Option<AutomodAction> {
    Some(match v.str_of("t").as_str() {
        "block" => AutomodAction::Block(v.opt_str("message")),
        "alert" => AutomodAction::Alert(v.opt_str("channel_id")?),
        "timeout" => AutomodAction::Timeout(v.opt_u64("duration_s")?),
        _ => return None,
    })
}

/// A rule as the host sends it.
pub(crate) fn rule(v: &Value) -> AutomodRule {
    AutomodRule {
        rule_id: v.str_of("rule_id"),
        name: v.str_of("name"),
        enabled: v.bool_of("enabled"),
        trigger: trigger_in(v.get("trigger").unwrap_or(&Value::Null)),
        actions: v.list_of("actions").iter().filter_map(action_in).collect(),
        exempt_roles: strings(v, "exempt_roles"),
        exempt_channels: strings(v, "exempt_channels"),
        creator_id: v.str_of("creator_id"),
        created_at: v.u64_of("created_at"),
        updated_at: v.u64_of("updated_at"),
    }
}

fn actions(list: Vec<AutomodAction>) -> Value {
    Value::Array(list.into_iter().map(action_out).collect())
}

impl Host for State {
    fn list(&mut self) -> Result<Vec<AutomodRule>, HostError> {
        let answer = self.send("automod.rules.list", None, &json!({}))?;
        Ok(answer.list_of("rules").iter().map(rule).collect())
    }

    fn create(&mut self, r: NewAutomodRule) -> Result<AutomodRule, HostError> {
        let body = json!({
            "name": r.name,
            "enabled": r.enabled,
            "trigger": trigger_out(r.trigger),
            "actions": actions(r.actions),
            "exempt_roles": r.exempt_roles,
            "exempt_channels": r.exempt_channels,
        });
        let answer = self.send("automod.rules.create", None, &body)?;
        Ok(rule(&answer))
    }

    fn edit(&mut self, rule_id: String, e: AutomodRuleEdit) -> Result<AutomodRule, HostError> {
        let body = Obj::new()
            .set("rule_id", rule_id)
            .opt("name", e.name)
            .opt("enabled", e.enabled)
            .opt("trigger", e.trigger.map(trigger_out))
            .opt("actions", e.actions.map(actions))
            .opt("exempt_roles", e.exempt_roles)
            .opt("exempt_channels", e.exempt_channels);
        let answer = self.send("automod.rules.update", None, &Value::from(body))?;
        if answer.get("rule_id").is_none() {
            return Err(host_error("INTERNAL", Some("unreadable response")));
        }
        Ok(rule(&answer))
    }

    fn delete(&mut self, rule_id: String) -> Result<(), HostError> {
        self.send("automod.rules.delete", None, &json!({ "rule_id": rule_id }))
            .map(drop)
    }
}
