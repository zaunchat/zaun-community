//! State-free checks shared by the channel commands.

use crate::command::object::Override;
use crate::command::{BodyError, check};
use crate::limits::{OVERRIDES_PER_CHANNEL, VOICE_BITRATE, VOICE_USER_LIMIT};
use crate::model::{ChannelKind, HistoryAccess};

pub(super) fn check_kind(kind: ChannelKind) -> Result<(), BodyError> {
    match kind {
        ChannelKind::Category
        | ChannelKind::Text
        | ChannelKind::Announcement
        | ChannelKind::Voice => Ok(()),
        ChannelKind::Forum => Err(BodyError::unsupported("kind.forum")),
        ChannelKind::Stage => Err(BodyError::unsupported("kind.stage")),
        // DMs are opened with `dm.open` (§8.15), never created as channels.
        ChannelKind::Dm => Err(BodyError::bad("kind", "a dm is opened with dm.open")),
    }
}

pub(super) fn check_user_limit(n: u32) -> Result<(), BodyError> {
    check::range("user_limit", n, VOICE_USER_LIMIT.0, VOICE_USER_LIMIT.1)
}

pub(super) fn check_bitrate(bps: u32) -> Result<(), BodyError> {
    check::range("bitrate", bps, VOICE_BITRATE.0, VOICE_BITRATE.1)
}

pub(super) fn check_overrides(field: &str, overrides: &[Override]) -> Result<(), BodyError> {
    check::count(field, overrides.len(), OVERRIDES_PER_CHANNEL)?;
    check::unique(field, overrides.iter().map(|o| &o.target))?;
    overrides.iter().try_for_each(|o| o.check(field))
}

pub(super) fn check_history(history: &HistoryAccess) -> Result<(), BodyError> {
    let (lo, hi) = crate::limits::LAST_N;
    match *history {
        HistoryAccess::LastN(n) => check::range("history", n, lo, hi),
        HistoryAccess::None | HistoryAccess::SinceJoined | HistoryAccess::Full => Ok(()),
    }
}
