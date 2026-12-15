//! `channel.update` (§8.2).

use crate::prelude::*;

use super::rules::{check_bitrate, check_history, check_user_limit};
use crate::command::object::Retention;
use crate::limits::{CHANNEL_NAME, CHANNEL_TOPIC_MAX, SLOWMODE_MAX_S};
use crate::model::{HistoryAccess, TypingMode};

/// `channel.update` (§8.2): any of the fields; `null` clears only `topic` and `parent_id`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Update {
    /// The channel (or on the envelope).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// New name.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub name: Patch<String>,
    /// New topic; `null` clears.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub topic: Patch<String>,
    /// New parent; `null` moves to the top level.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub parent_id: Patch<ChannelId>,
    /// New slowmode.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub slowmode_s: Patch<u32>,
    /// Lock or unlock.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub locked: Patch<bool>,
    /// Who sees typing (§10.5): `named`, `anonymous` or `off`.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub typing: Patch<TypingMode>,
    /// New retention.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub retention: Patch<Retention>,
    /// Re-link to or detach from the parent's overrides.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub sync_with_parent: Patch<bool>,
    /// New history policy (increments `history_rev`).
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub history: Patch<HistoryAccess>,
    /// Experimental (Appendix A); owner only.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub public_distribution: Patch<bool>,
    /// Voice channels only: new `user_limit` (1–99); `null` removes it.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub user_limit: Patch<u32>,
    /// Voice channels only: new Opus bitrate, bits per second (8 000–128 000); `null`
    /// restores the default ([`VOICE_BITRATE_DEFAULT`]).
    ///
    /// [`VOICE_BITRATE_DEFAULT`]: crate::limits::VOICE_BITRATE_DEFAULT
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub bitrate: Patch<u32>,
}

impl Validate for Update {
    /// SPEC: "any of" is read as "at least one". `public_distribution: true` is Appendix A
    /// (experimental, not v1) and is refused with `UNSUPPORTED_FEATURE`.
    fn validate(&self) -> Result<(), BodyError> {
        let untouched = self.name.is_keep()
            && self.topic.is_keep()
            && self.parent_id.is_keep()
            && self.slowmode_s.is_keep()
            && self.locked.is_keep()
            && self.typing.is_keep()
            && self.retention.is_keep()
            && self.sync_with_parent.is_keep()
            && self.history.is_keep()
            && self.public_distribution.is_keep()
            && self.user_limit.is_keep()
            && self.bitrate.is_keep();
        if untouched {
            return Err(BodyError::bad("body", "no field to update"));
        }
        check::not_null("name", &self.name)?;
        check::not_null("slowmode_s", &self.slowmode_s)?;
        check::not_null("locked", &self.locked)?;
        check::not_null("typing", &self.typing)?;
        check::not_null("retention", &self.retention)?;
        check::not_null("sync_with_parent", &self.sync_with_parent)?;
        check::not_null("history", &self.history)?;
        check::not_null("public_distribution", &self.public_distribution)?;
        if let Some(name) = check::set(&self.name) {
            check::text("name", name, CHANNEL_NAME)?;
        }
        if let Some(topic) = check::set(&self.topic) {
            check::text("topic", topic, (0, CHANNEL_TOPIC_MAX))?;
        }
        if let Some(s) = check::set(&self.slowmode_s) {
            check::range("slowmode_s", *s, 0, SLOWMODE_MAX_S)?;
        }
        if let Some(r) = check::set(&self.retention) {
            r.check("retention")?;
        }
        if let Some(h) = check::set(&self.history) {
            check_history(h)?;
        }
        if let Some(n) = check::set(&self.user_limit) {
            check_user_limit(*n)?;
        }
        if let Some(bps) = check::set(&self.bitrate) {
            check_bitrate(*bps)?;
        }
        if check::set(&self.public_distribution) == Some(&true) {
            return Err(BodyError::unsupported("public_distribution"));
        }
        Ok(())
    }
}
