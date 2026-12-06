//! `bot.update` (§8.13).

use crate::prelude::*;

use super::source::InstallSource;
use crate::ids::AttachmentId;

/// `bot.update`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    /// The bot.
    pub bot_id: BotId,
    /// The new package.
    pub package: AttachmentId,
    /// As `bot.install`'s `source`, for the new package.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<InstallSource>,
}

impl Validate for Update {
    fn validate(&self) -> Result<(), BodyError> {
        self.source
            .as_ref()
            .map_or(Ok(()), |s| s.check(self.package))
    }
}
