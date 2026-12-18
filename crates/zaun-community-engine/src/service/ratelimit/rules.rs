//! Default host rate limits (governance.md §10, specification §12): configuration, not
//! protocol. A rule is named `<scope>.<category>`, e.g. `member.messages`; the persisted
//! admission and creation quotas are named `quota.<rate_counters scope>`.

use std::collections::HashMap;

use serde_json::{Map, Value, json};
use zaun_community_protocol::envelope::RateCategory as K;

use crate::service::ratelimit::abuse::Preset;
use crate::service::ratelimit::bucket::Rule;
use crate::service::ratelimit::standing::PROBATION_SHARE;

const SECOND: u64 = 1_000;
const MINUTE: u64 = 60 * SECOND;
const HOUR: u64 = 60 * MINUTE;

/// Category names as on the wire (§11).
pub const CATEGORIES: &[(&str, K)] = &[
    ("commands", K::Commands),
    ("membership_request", K::MembershipRequest),
    ("invite_redeem", K::InviteRedeem),
    ("messages", K::Messages),
    ("attachments", K::Attachments),
    ("history", K::History),
    ("search", K::Search),
    ("sync", K::Sync),
    ("reactions", K::Reactions),
    ("mentions", K::Mentions),
    ("voice", K::Voice),
    ("community_create", K::CommunityCreate),
    ("reports", K::Reports),
    ("interactions", K::Interactions),
    ("hello", K::Hello),
    ("profile", K::Profile),
    ("moderation", K::Moderation),
    ("dms", K::Dms),
];

/// Whether `name` names a rule `Rules::set` takes (for configuration checks).
#[must_use]
pub fn known(name: &str) -> bool {
    Rules::default().set(name, Rule::new(1, 1))
}

/// The wire name of `k` (§11).
#[must_use]
pub fn category_name(k: K) -> &'static str {
    CATEGORIES
        .iter()
        .find(|c| c.1 == k)
        .map_or("other", |c| c.0)
}

/// The default in-memory rules: `(scope, category, burst, window_ms)`.
// SPEC: governance.md marks every default provisional. Sustained rates follow it (commands
// 20/s, messages 2/s, reactions 1/s, history 30/min) with larger bursts; every rule applies
// to owners and administrators too (§12). Sync is raised above governance's 30/min: a
// reconnect pages up to 5 `sync.resume` chunks, a `sync.events` for every stream left with
// `has_more` and, after a resync, 9 snapshot pages; the in-flight window, not this bucket,
// paces how fast those pages reach the member.
pub const DEFAULTS: &[(&str, K, u32, u64)] = &[
    ("connection", K::Commands, 120, 6 * SECOND),
    ("member", K::Commands, 120, 6 * SECOND),
    ("host", K::Commands, 5_000, SECOND),
    // `session.hello` signs a proof (§6.2); before a binding only the connection and the host
    // bound it.
    ("connection", K::Hello, 6, MINUTE),
    ("member", K::Hello, 6, MINUTE),
    ("host", K::Hello, 100, SECOND),
    ("connection", K::MembershipRequest, 5, MINUTE),
    ("community", K::MembershipRequest, 60, MINUTE),
    ("host", K::MembershipRequest, 600, MINUTE),
    ("connection", K::InviteRedeem, 5, MINUTE),
    ("invite", K::InviteRedeem, 30, MINUTE),
    ("community", K::InviteRedeem, 60, MINUTE),
    ("host", K::InviteRedeem, 600, MINUTE),
    ("connection", K::CommunityCreate, 3, MINUTE),
    ("host", K::CommunityCreate, 30, MINUTE),
    ("member", K::Messages, 120, MINUTE),
    ("channel", K::Messages, 150, 3 * SECOND),
    ("community", K::Messages, 600, 3 * SECOND),
    ("host", K::Messages, 2_000, SECOND),
    ("member", K::Attachments, 10, MINUTE),
    // Upload bytes, in MiB: a few large files an hour per member, more for the community.
    ("member_bytes", K::Attachments, 4_096, HOUR),
    ("community_bytes", K::Attachments, 65_536, HOUR),
    ("member", K::Mentions, 200, MINUTE),
    ("member", K::Reactions, 60, MINUTE),
    ("channel", K::Reactions, 100, SECOND),
    ("community", K::Reactions, 300, SECOND),
    ("member", K::Voice, 300, MINUTE),
    ("member_keys", K::Voice, 20, MINUTE),
    ("member_target", K::Voice, 60, MINUTE),
    ("member_keys_request", K::Voice, 10, MINUTE),
    ("community", K::Voice, 3_000, MINUTE),
    ("host", K::Voice, 2_000, SECOND),
    ("member", K::History, 30, MINUTE),
    ("community", K::History, 600, MINUTE),
    ("host", K::History, 100, SECOND),
    // `message.search` reads every channel's index under a time budget (§8.5): about one
    // search every two seconds per member, and a host-wide ceiling well under what the
    // budget allows the engine thread per second.
    ("member", K::Search, 20, MINUTE),
    ("community", K::Search, 300, MINUTE),
    ("host", K::Search, 20, SECOND),
    ("member", K::Sync, 240, MINUTE),
    ("community", K::Sync, 6_000, MINUTE),
    ("host", K::Sync, 300, SECOND),
    ("member", K::Interactions, 60, MINUTE),
    ("community", K::Interactions, 1_200, MINUTE),
    ("member", K::Profile, 5, MINUTE),
    ("community", K::Profile, 300, MINUTE),
    // Direct-message requests between members (§8.15.1): ten an hour per member.
    ("member", K::Dms, 10, HOUR),
    ("community", K::Dms, 600, HOUR),
    // F6: a moderator's own budget, with no community aggregate a raid could drain; the
    // host bound is charged to holders of a moderation bit only.
    ("member", K::Moderation, 60, MINUTE),
    ("host", K::Moderation, 100, SECOND),
    // A bot's own budgets, on top of its member buckets (which bound its bursts): over an
    // hour, since a bot never sleeps and a loop would otherwise run at its burst rate all
    // day. About one post, one edit and one reaction a second, ten commands a second; the
    // owner lets a bot go faster with `BYPASS_SLOWMODE` (`bot_boost_pct`). Every bot
    // together also gets only `bots_host_pct` of each host-wide rule (`bots.*`, derived).
    ("bot", K::Commands, 36_000, HOUR),
    ("bot", K::Messages, 3_600, HOUR),
    ("bot_edits", K::Messages, 3_600, HOUR),
    ("bot", K::Reactions, 3_600, HOUR),
];

/// The persisted quotas (`rate_counters`): `(scope, limit, fixed window)`. The community
/// admission quota is the policy's `join_rate.per_hour`. Reports (`report_community`, ≤ 10
/// per member per 24 h) are limited by the `report.create` handler itself.
pub const QUOTAS: &[(&str, u32, u64)] = &[
    ("community_create_host", 10, HOUR),
    ("admission_invite", 300, HOUR),
    ("membership_request_host", 1_000, HOUR),
];

/// New connections host-wide (`host.connections`): 50 a second, 200 at once.
pub const OPENS: Rule = Rule::new(200, 4 * SECOND);

/// The categories `session.welcome.limits.rate` reports, at the member scope.
const HINTED: [K; 10] = [
    K::Messages,
    K::Reactions,
    K::Mentions,
    K::Attachments,
    K::History,
    K::Search,
    K::Sync,
    K::Profile,
    K::Interactions,
    K::Commands,
];

/// What `session.welcome.limits.rate` tells clients, kept on the host's info so the
/// welcome can read it: the member-scope rules and the abuse settings that scale them.
#[derive(Debug, Clone)]
pub struct RateHints {
    /// `[burst, window_ms]` by category ([`Rules::hints`]).
    pub map: Map<String, Value>,
    /// The settings `scale_pct` is computed with.
    pub abuse: crate::service::ratelimit::abuse::AbuseConfig,
}

impl Default for RateHints {
    fn default() -> Self {
        Self {
            map: Rules::default().hints(),
            abuse: crate::service::ratelimit::abuse::AbuseConfig::default(),
        }
    }
}

/// The rule set in force.
#[derive(Debug, Clone)]
pub struct Rules {
    rules: HashMap<(&'static str, K), Rule>,
    quotas: HashMap<&'static str, Rule>,
    /// New connections host-wide.
    pub opens: Rule,
}

impl Default for Rules {
    fn default() -> Self {
        Self::preset(Preset::Default)
    }
}

const SCOPES: &[&str] = &[
    "connection",
    "member",
    "member_keys",
    "member_target",
    "member_keys_request",
    "member_bytes",
    "invite",
    "channel",
    "community",
    "community_bytes",
    "probation",
    "bot",
    "bot_edits",
    "bots",
    "host",
];

impl Rules {
    /// The defaults under `preset`: each rule's burst scaled as [`Preset::scale`] says.
    #[must_use]
    pub fn preset(preset: Preset) -> Self {
        Self {
            rules: DEFAULTS
                .iter()
                .map(|&(s, k, burst, window)| {
                    ((s, k), Rule::new(burst, window).scaled(preset.scale(s)))
                })
                .collect(),
            quotas: QUOTAS
                .iter()
                .map(|&(s, limit, window)| (s, Rule::new(limit, window)))
                .collect(),
            opens: OPENS.scaled(preset.scale("host")),
        }
    }

    /// `session.welcome.limits.rate`: `[burst, window_ms]` of the member-scope rules a
    /// client may pace itself by.
    #[must_use]
    pub fn hints(&self) -> Map<String, Value> {
        HINTED
            .iter()
            .filter_map(|&k| {
                let r = self.get("member", k)?;
                Some((category_name(k).to_owned(), json!([r.burst, r.window_ms])))
            })
            .collect()
    }

    /// The rule of `scope` for `category`, if limited. Unless set itself, `probation` is
    /// [`PROBATION_SHARE`]'s slice of the `community` rule: a quarter of its burst (at least
    /// one) over the same window.
    #[must_use]
    pub fn get(&self, scope: &'static str, category: K) -> Option<Rule> {
        let own = self.rules.get(&(scope, category)).copied();
        if own.is_some() || scope != "probation" {
            return own;
        }
        self.rules.get(&("community", category)).map(|r| {
            let burst = (r.burst / PROBATION_SHARE).max(1);
            Rule::new(burst, r.window_ms)
        })
    }

    /// The persisted quota `scope`.
    #[must_use]
    pub fn quota(&self, scope: &'static str) -> Option<Rule> {
        self.quotas.get(scope).copied()
    }

    /// Sets rule `name` (`<scope>.<category>`, `quota.<scope>` or `host.connections`);
    /// `false` if unknown.
    pub fn set(&mut self, name: &str, rule: Rule) -> bool {
        let Some((scope, rest)) = name.split_once('.') else {
            return false;
        };
        if name == "host.connections" {
            self.opens = rule;
            return true;
        }
        if scope == "quota" {
            if let Some(&(s, _, _)) = QUOTAS.iter().find(|q| q.0 == rest) {
                self.quotas.insert(s, rule);
                return true;
            }
            return false;
        }
        let scope = SCOPES.iter().find(|s| **s == scope);
        let category = CATEGORIES.iter().find(|c| c.0 == rest);
        match (scope, category) {
            (Some(s), Some(&(_, k))) => {
                self.rules.insert((s, k), rule);
                true
            }
            _ => false,
        }
    }
}
