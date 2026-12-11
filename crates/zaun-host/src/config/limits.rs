//! `[limits]` (`hosting.md`, "Rate limits"; specification §12): a preset, the abuse
//! settings and single rules on top. Every value is checked here, so `doctor` reports a bad
//! one before the host starts.

use std::collections::BTreeMap;

use serde::Deserialize;
use zaun_community_engine::{AbuseConfig, Engine, RatePreset, rate_rule_known};

use super::ConfigError;

const HOUR_MS: u64 = 3_600_000;

/// `[limits]` as written; every key optional.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawLimits {
    preset: Option<String>,
    duplicates: Option<u8>,
    near_duplicates: Option<u8>,
    uploads_in_progress: Option<u8>,
    bot_boost_pct: Option<u16>,
    bots_host_pct: Option<u16>,
    strikes: Option<u8>,
    cooldown_s: Option<u64>,
    cooldown_max_s: Option<u64>,
    raid_joins: Option<u32>,
    new_member_hours: Option<u64>,
    new_member_pct: Option<u16>,
    shed_at_pct: Option<u32>,
    /// `"<scope>.<category>" = [burst, window_s]`.
    #[serde(default)]
    rules: BTreeMap<String, (u32, u64)>,
}

/// The checked `[limits]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitsConfig {
    /// The preset the rules start from.
    pub preset: &'static str,
    /// The abuse settings.
    pub abuse: AbuseConfig,
    /// Single rules over the preset: name, burst, window ms.
    pub rules: Vec<(String, u32, u64)>,
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            preset: "default",
            abuse: AbuseConfig::default(),
            rules: Vec::new(),
        }
    }
}

fn range<T: PartialOrd>(
    v: Option<T>,
    lo: T,
    hi: T,
    key: &'static str,
    text: &'static str,
) -> Result<Option<T>, ConfigError> {
    match v {
        Some(v) if v < lo || v > hi => Err(ConfigError::Range(key, text)),
        other => Ok(other),
    }
}

impl RawLimits {
    /// The limits, checked.
    pub(super) fn check(self) -> Result<LimitsConfig, ConfigError> {
        let name = self.preset.as_deref().unwrap_or("default");
        let (preset, preset_name) = match RatePreset::named(name) {
            Some(p) => (
                p,
                ["small", "default", "large", "strict"]
                    .into_iter()
                    .find(|n| *n == name)
                    .unwrap_or("default"),
            ),
            None => {
                return Err(ConfigError::Range(
                    "limits.preset",
                    "small, default, large, strict",
                ));
            }
        };
        let mut a = preset.abuse();
        if let Some(v) = range(self.duplicates, 0, 8, "limits.duplicates", "0..=8")? {
            a.duplicates = v;
        }
        if let Some(v) = range(
            self.near_duplicates,
            0,
            16,
            "limits.near_duplicates",
            "0..=16",
        )? {
            a.near_duplicates = v;
        }
        if let Some(v) = range(
            self.uploads_in_progress,
            0,
            64,
            "limits.uploads_in_progress",
            "0..=64",
        )? {
            a.uploads = v;
        }
        if let Some(v) = range(
            self.bot_boost_pct,
            100,
            1_000,
            "limits.bot_boost_pct",
            "100..=1000",
        )? {
            a.bot_boost_pct = v;
        }
        if let Some(v) = range(
            self.bots_host_pct,
            5,
            100,
            "limits.bots_host_pct",
            "5..=100",
        )? {
            a.bots_host_pct = v;
        }
        if let Some(v) = range(self.strikes, 0, 100, "limits.strikes", "0..=100")? {
            a.strikes = v;
        }
        if let Some(v) = range(self.cooldown_s, 1, 3_600, "limits.cooldown_s", "1..=3600")? {
            a.cooldown_ms = v * 1000;
        }
        if let Some(v) = range(
            self.cooldown_max_s,
            1,
            86_400,
            "limits.cooldown_max_s",
            "1..=86400",
        )? {
            a.cooldown_max_ms = v * 1000;
        }
        if a.cooldown_max_ms < a.cooldown_ms {
            return Err(ConfigError::Range(
                "limits.cooldown_max_s",
                "at least cooldown_s",
            ));
        }
        if let Some(v) = range(
            self.raid_joins,
            0,
            100_000,
            "limits.raid_joins",
            "0..=100000",
        )? {
            a.raid_joins = v;
        }
        if let Some(v) = range(
            self.new_member_hours,
            0,
            720,
            "limits.new_member_hours",
            "0..=720",
        )? {
            a.new_member_ms = v * HOUR_MS;
        }
        if let Some(v) = range(
            self.new_member_pct,
            10,
            100,
            "limits.new_member_pct",
            "10..=100",
        )? {
            a.new_pct = v;
            a.raid_new_pct = a.raid_new_pct.min(v);
        }
        if let Some(v) = range(self.shed_at_pct, 50, 100, "limits.shed_at_pct", "50..=100")? {
            a.shed_bulk = v * 10;
            a.shed_signals = v * 10 * 2 / 3;
        }
        let mut rules = Vec::new();
        for (rule, (burst, window_s)) in self.rules {
            if !rate_rule_known(&rule) {
                return Err(ConfigError::UnknownRateRule(rule));
            }
            if !(1..=1_000_000).contains(&burst) || !(1..=86_400).contains(&window_s) {
                return Err(ConfigError::Range(
                    "limits.rules",
                    "[1..=1000000, 1..=86400 s]",
                ));
            }
            rules.push((rule, burst, window_s * 1000));
        }
        Ok(LimitsConfig {
            preset: preset_name,
            abuse: a,
            rules,
        })
    }
}

impl LimitsConfig {
    /// Sets these limits on `engine`: the preset, then the abuse settings, then each rule.
    pub fn apply(&self, engine: &mut Engine) {
        engine.set_rate_preset(self.preset);
        engine.set_abuse_config(self.abuse);
        for (name, burst, window_ms) in &self.rules {
            engine.set_rate_limit(name, *burst, *window_ms);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::FileConfig;
    use super::*;

    #[test]
    fn limits_default_to_the_default_preset_and_take_overrides() {
        let base = "data_dir = \"/d\"\n";
        assert_eq!(
            FileConfig::parse(base).unwrap().limits,
            LimitsConfig::default()
        );
        let text = format!(
            "{base}[limits]\npreset = \"large\"\nduplicates = 2\nshed_at_pct = 90\n\
             near_duplicates = 6\nuploads_in_progress = 2\nbot_boost_pct = 300\n\
             bots_host_pct = 40\n\
             [limits.rules]\n\"member.messages\" = [60, 60]\n\"host.connections\" = [100, 2]\n\
             \"bot.messages\" = [60, 3600]\n\"bots.commands\" = [500, 1]\n"
        );
        let l = FileConfig::parse(&text).unwrap().limits;
        assert_eq!(l.preset, "large");
        assert_eq!(
            (l.abuse.duplicates, l.abuse.shed_bulk, l.abuse.raid_joins),
            (2, 900, 120)
        );
        assert_eq!(
            (
                l.abuse.near_duplicates,
                l.abuse.uploads,
                l.abuse.bot_boost_pct,
                l.abuse.bots_host_pct
            ),
            (6, 2, 300, 40)
        );
        assert_eq!(
            l.rules,
            vec![
                ("bot.messages".into(), 60, 3_600_000),
                ("bots.commands".into(), 500, 1_000),
                ("host.connections".into(), 100, 2_000),
                ("member.messages".into(), 60, 60_000)
            ]
        );
    }

    #[test]
    fn bad_limits_are_refused_by_name_without_their_value() {
        let base = "data_dir = \"/d\"\n[limits]\n";
        for bad in [
            "preset = \"huge\"",
            "duplicates = 9",
            "near_duplicates = 17",
            "uploads_in_progress = 65",
            "bot_boost_pct = 50",
            "bots_host_pct = 1",
            "new_member_pct = 5",
            "shed_at_pct = 20",
            "cooldown_s = 60\ncooldown_max_s = 30",
            "unknown = 1",
            "[limits.rules]\n\"member.nonsense\" = [1, 1]",
            "[limits.rules]\n\"member.messages\" = [0, 60]",
            "[limits.rules]\n\"member.messages\" = [10, 0]",
            "[limits.rules]\n\"bot.nonsense\" = [1, 1]",
        ] {
            let e = FileConfig::parse(&format!("{base}{bad}\n"));
            assert!(e.is_err(), "{bad}");
        }
    }
}
