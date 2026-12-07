//! `[expressions]` (`hosting.md`, "Custom emoji and stickers"): whether communities on this
//! host may have custom emoji and stickers, how many, and how many image bytes each.

use serde::Deserialize;
use zaun_community_engine::expression_store::ExpressionLimits;
use zaun_community_protocol::expression::{EMOJIS_MAX, STICKERS_MAX};

use super::ConfigError;
use super::raw::MB;

/// `[expressions]` as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct RawExpressions {
    enabled: bool,
    max_emojis: u32,
    max_stickers: u32,
    community_quota_mb: u64,
}

impl Default for RawExpressions {
    fn default() -> Self {
        let d = ExpressionLimits::default();
        Self {
            enabled: true,
            max_emojis: d.max_emojis,
            max_stickers: d.max_stickers,
            community_quota_mb: d.max_bytes / MB,
        }
    }
}

impl RawExpressions {
    /// The limits, or `None` when `enabled = false`.
    pub(super) fn check(&self) -> Result<Option<ExpressionLimits>, ConfigError> {
        if self.max_emojis > EMOJIS_MAX {
            return Err(ConfigError::Range("expressions.max_emojis", "0..=250"));
        }
        if self.max_stickers > STICKERS_MAX {
            return Err(ConfigError::Range("expressions.max_stickers", "0..=100"));
        }
        if !(1..=1024).contains(&self.community_quota_mb) {
            return Err(ConfigError::Range(
                "expressions.community_quota_mb",
                "1..=1024",
            ));
        }
        Ok(self.enabled.then_some(ExpressionLimits {
            max_emojis: self.max_emojis,
            max_stickers: self.max_stickers,
            max_bytes: self.community_quota_mb * MB,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::FileConfig;
    use super::*;

    #[test]
    fn expressions_default_on_can_be_turned_off_and_are_bounded() {
        let base = "data_dir = \"/d\"\n";
        let on = FileConfig::parse(base).unwrap();
        assert_eq!(on.expressions, Some(ExpressionLimits::default()));
        let custom = format!("{base}[expressions]\nmax_emojis = 250\ncommunity_quota_mb = 8\n");
        let e = FileConfig::parse(&custom).unwrap().expressions.unwrap();
        assert_eq!((e.max_emojis, e.max_bytes), (250, 8 * MB));
        let off = FileConfig::parse(&format!("{base}[expressions]\nenabled = false\n")).unwrap();
        assert_eq!(off.expressions, None);
        for bad in [
            "max_emojis = 251",
            "max_stickers = 101",
            "community_quota_mb = 0",
            "community_quota_mb = 2048",
            "unknown = 1",
        ] {
            let text = format!("{base}[expressions]\n{bad}\n");
            assert!(FileConfig::parse(&text).is_err(), "{bad}");
        }
    }
}
