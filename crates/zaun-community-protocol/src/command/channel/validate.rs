//! State-free checks of the channel update commands.

use super::{
    Delete, PermissionsUpdate, Reorder, Update, check_history, check_overrides, check_user_limit,
};
use crate::command::{BodyError, Validate, check};
use crate::limits::{
    CHANNEL_NAME, CHANNEL_TOPIC_MAX, CHANNELS_PER_COMMUNITY, OVERRIDES_PER_CHANNEL, SLOWMODE_MAX_S,
};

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
            && self.user_limit.is_keep();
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
        if check::set(&self.public_distribution) == Some(&true) {
            return Err(BodyError::unsupported("public_distribution"));
        }
        Ok(())
    }
}

impl Validate for Delete {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for Reorder {
    fn validate(&self) -> Result<(), BodyError> {
        if self.positions.is_empty() {
            return Err(BodyError::bad("positions", "is empty"));
        }
        check::count("positions", self.positions.len(), CHANNELS_PER_COMMUNITY)?;
        check::unique("positions", self.positions.iter().map(|p| &p.channel_id))?;
        if self
            .positions
            .iter()
            .any(|p| p.parent_id == Some(p.channel_id))
        {
            return Err(BodyError::bad(
                "positions",
                "a channel cannot be its own parent",
            ));
        }
        Ok(())
    }
}

impl Validate for PermissionsUpdate {
    /// Both lists ≤ 100, no target twice, at least one entry.
    fn validate(&self) -> Result<(), BodyError> {
        if self.set.is_empty() && self.remove.is_empty() {
            return Err(BodyError::bad("body", "no override to change"));
        }
        check_overrides("set", &self.set)?;
        check::count("remove", self.remove.len(), OVERRIDES_PER_CHANNEL)?;
        let targets = self.set.iter().map(|o| &o.target).chain(&self.remove);
        check::unique("remove", targets)
    }
}
