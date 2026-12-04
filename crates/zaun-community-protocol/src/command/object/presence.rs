//! Activities shown with a member's presence (specification §10.5), in Discord's model:
//! "Playing X", "Listening to X", … Plain data: no pictures, and a link only for streaming.

use serde::{Deserialize, Serialize};

use super::embed::link;
use crate::command::{BodyError, check};
use crate::limits::ACTIVITY_MAX;

/// What the member is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityType {
    /// "Playing {name}".
    Playing,
    /// "Streaming {name}", with a link.
    Streaming,
    /// "Listening to {name}".
    Listening,
    /// "Watching {name}".
    Watching,
    /// "Competing in {name}".
    Competing,
    /// `{emoji} {name}`: free text.
    Custom,
}

/// An activity (§10.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    /// The kind.
    #[serde(rename = "type")]
    pub kind: ActivityType,
    /// 1–128 scalars: the game, song, show, …
    pub name: String,
    /// ≤ 128 scalars: e.g. the track or the level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
    /// ≤ 128 scalars: e.g. the artist or the party size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// `streaming` only: where to watch (`https://`, the §8.5 link rules; opened only
    /// after the reader confirms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// When it started, ms since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
    /// `custom` only: a Unicode emoji.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
}

impl Activity {
    /// The state-free rules.
    ///
    /// # Errors
    /// The first violated rule, with the field named `activity.<field>`.
    pub fn check(&self) -> Result<(), BodyError> {
        check::text("activity.name", &self.name, (1, ACTIVITY_MAX))?;
        check::opt_text(
            "activity.details",
            self.details.as_deref(),
            (0, ACTIVITY_MAX),
        )?;
        check::opt_text("activity.state", self.state.as_deref(), (0, ACTIVITY_MAX))?;
        if let Some(at) = self.started_at {
            check::json_safe("activity.started_at", at)?;
        }
        match (&self.url, self.kind) {
            (Some(url), ActivityType::Streaming) => link("activity.url", url)?,
            (Some(_), _) => return Err(BodyError::bad("activity.url", "only for streaming")),
            (None, _) => {}
        }
        match (&self.emoji, self.kind) {
            (Some(e), ActivityType::Custom) => check::emoji("activity.emoji", e),
            (Some(_), _) => Err(BodyError::bad("activity.emoji", "only for custom")),
            (None, _) => Ok(()),
        }
    }
}
