//! Emergency lockdown commands (specification §8.10, governance §9).
//!
//! There is no `moderation.lockdown.update` command: renewal is a new `enable`, which
//! replaces the active lockdown (§8.10, permissions §4.6); the `lockdown.update` audit action
//! (§8.8) records such a replacement. An unknown `moderation.lockdown.*` type gets
//! `UNSUPPORTED_COMMAND`.

use serde::{Deserialize, Serialize};

use super::object::{LockdownView, Restriction};
use super::{BodyError, Validate, check};
use crate::limits::{DAY_MS, LOCKDOWN_MS, REASON_MAX, SLOWMODE_MAX_S};

/// Largest `newcomer_window_s`: 30 days (§8.10).
pub const NEWCOMER_WINDOW_MAX_S: u64 = 30 * DAY_MS / 1000;

/// `moderation.lockdown.get` (`{}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Get {}

/// `moderation.lockdown.get` response (§8.10): `{ "lockdown": object | null }`, the full form
/// for `MANAGE_SAFETY` holders, otherwise the public form; `null` when none is active.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetResponse {
    /// The lockdown as the caller may see it; `null` when none is active.
    #[serde(default)]
    pub lockdown: Option<LockdownView>,
}

/// `moderation.lockdown.enable` (§8.10); responds with the full
/// [`Lockdown`](super::object::Lockdown).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enable {
    /// ≥ 1, each once.
    pub restrictions: Vec<Restriction>,
    /// 60 – 604 800 s. Required.
    pub expires_in_s: u64,
    /// ≤ 21 600 s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forced_slowmode_s: Option<u32>,
    /// 1 s – 30 days; only with `restrict_newcomers`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newcomer_window_s: Option<u64>,
    /// ≤ 512 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `moderation.lockdown.disable` (`{}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Disable {}

impl Validate for Get {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for Disable {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for Enable {
    /// `newcomer_window_s` without `restrict_newcomers` is `BAD_REQUEST` (§8.10).
    ///
    /// SPEC: §8.10 gives no lower bound for `newcomer_window_s`; a window of 0 would restrict
    /// nobody, so it is refused as well (the range is 1 s – 30 days).
    fn validate(&self) -> Result<(), BodyError> {
        if self.restrictions.is_empty() {
            return Err(BodyError::bad("restrictions", "at least one is required"));
        }
        check::unique("restrictions", &self.restrictions)?;
        let (lo, hi) = LOCKDOWN_MS;
        check::range("expires_in_s", self.expires_in_s, lo / 1000, hi / 1000)?;
        if let Some(s) = self.forced_slowmode_s {
            check::range("forced_slowmode_s", s, 0, SLOWMODE_MAX_S)?;
        }
        if let Some(window) = self.newcomer_window_s {
            check::range("newcomer_window_s", window, 1, NEWCOMER_WINDOW_MAX_S)?;
            if !self.restrictions.contains(&Restriction::RestrictNewcomers) {
                return Err(BodyError::bad(
                    "newcomer_window_s",
                    "needs restrict_newcomers",
                ));
            }
        }
        check::opt_text("reason", self.reason.as_deref(), (0, REASON_MAX))
    }
}
