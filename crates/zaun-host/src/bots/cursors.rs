//! A hosted bot's stream cursors, kept across host restarts.
//!
//! A bot's session is a protocol client like any member's, and a client resumes its streams
//! from its cursors. A session that starts with none reads every stream from its floor, so
//! before 0.9.1 each restart handed every bot the whole retained history again as new events
//! (a counting bot then deleted every number as out of turn). Now the bridge writes the
//! cursors as events reach the bot (`<storage_dir>/<bot_id>/cursors.json`, next to its
//! `kv.db`, so uninstalling deletes them) and a new session starts from them: the bot gets
//! only what it missed while it was stopped. Without them (a new install, the first start on
//! 0.9.1, or a stop longer than [`CATCH_UP_MAX_MS`]) it starts at the heads and gets only
//! what happens from then on.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zaun_community_protocol::client::Session;
use zaun_community_protocol::command::object::{ChannelCursor, Cursors};
use zaun_community_protocol::ids::{BotId, HostId, Incarnation};

/// How long a bot may have been stopped and still be handed what it missed. Past it, what
/// happened meanwhile is old news: the bot starts at the heads.
pub(super) const CATCH_UP_MAX_MS: u64 = 10 * 60 * 1_000;

/// What is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Saved {
    /// The host database's life the cursors belong to (another one drops them, §6.3).
    pub incarnation: Option<(HostId, Incarnation)>,
    /// The member stream and each channel, as delivered.
    pub cursors: Cursors,
    /// When this was written, ms.
    pub saved_ms: u64,
}

impl Saved {
    /// The session's cursors now.
    pub(super) fn of(session: &Session, now_ms: u64) -> Self {
        let table = session.cursors();
        let channels = table
            .resume_bodies()
            .into_iter()
            .flat_map(|b| b.channels)
            .map(|c| ChannelCursor {
                channel_id: c.channel_id,
                seq: c.after,
            })
            .collect();
        Self {
            incarnation: session.incarnation(),
            cursors: Cursors {
                member: table.member(),
                channels,
            },
            saved_ms: now_ms,
        }
    }

    /// Whether these cursors say the same as `other` (the time aside).
    pub(super) fn same(&self, other: &Self) -> bool {
        self.incarnation == other.incarnation && self.cursors == other.cursors
    }

    /// Whether a session starting at `now_ms` resumes from these.
    pub(super) const fn fresh(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.saved_ms) <= CATCH_UP_MAX_MS
    }
}

fn path(dir: &Path, bot: BotId) -> PathBuf {
    dir.join(bot.to_b64()).join("cursors.json")
}

/// The bot's saved cursors; `None` when there are none or they cannot be read.
pub(super) fn load(dir: &Path, bot: BotId) -> Option<Saved> {
    let bytes = std::fs::read(path(dir, bot)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Writes the bot's cursors (a temporary file renamed over the old one: a crash leaves the
/// old or the new, never half of one).
///
/// # Errors
/// I/O errors.
pub(super) fn save(dir: &Path, bot: BotId, saved: &Saved) -> std::io::Result<()> {
    let file = path(dir, bot);
    let Some(folder) = file.parent() else {
        return Ok(());
    };
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)?;
    let tmp = folder.join("cursors.json.tmp");
    let json = serde_json::to_vec(saved).map_err(std::io::Error::other)?;
    let mut out = std::fs::File::create(&tmp)?;
    out.write_all(&json)?;
    drop(out);
    std::fs::rename(&tmp, &file)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use zaun_community_protocol::ids::ChannelId;

    #[test]
    fn round_trips_and_ages() {
        let dir = tempfile::tempdir().unwrap();
        let bot = BotId::from_bytes([3; 16]);
        assert_eq!(load(dir.path(), bot), None);
        let saved = Saved {
            incarnation: Some((
                HostId::from_bytes([1; 32]),
                Incarnation::from_bytes([2; 16]),
            )),
            cursors: Cursors {
                member: 36,
                channels: vec![ChannelCursor {
                    channel_id: ChannelId::from_bytes([4; 16]),
                    seq: 80,
                }],
            },
            saved_ms: 1_000,
        };
        save(dir.path(), bot, &saved).unwrap();
        save(dir.path(), bot, &saved).unwrap();
        let back = load(dir.path(), bot).unwrap();
        assert_eq!(back, saved);
        assert!(back.fresh(1_000 + CATCH_UP_MAX_MS));
        assert!(!back.fresh(1_001 + CATCH_UP_MAX_MS));
    }
}
