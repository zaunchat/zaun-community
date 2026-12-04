//! Stored text of channel kinds and history policies (`schema.md`, `channels`).

use zaun_community_protocol::model::{ChannelKind, HistoryAccess};

/// The stored text of a channel kind.
#[must_use]
pub const fn kind_text(kind: ChannelKind) -> &'static str {
    match kind {
        ChannelKind::Category => "category",
        ChannelKind::Text => "text",
        ChannelKind::Announcement => "announcement",
        ChannelKind::Forum => "forum",
        ChannelKind::Voice => "voice",
        ChannelKind::Stage => "stage",
        // A DM is stored as text; `dm_channels` marks it (§8.15).
        ChannelKind::Dm => "text",
    }
}

pub(super) fn parse_kind(text: &str) -> Option<ChannelKind> {
    [
        ChannelKind::Category,
        ChannelKind::Text,
        ChannelKind::Announcement,
        ChannelKind::Forum,
        ChannelKind::Voice,
        ChannelKind::Stage,
    ]
    .into_iter()
    .find(|k| kind_text(*k) == text)
}

/// The stored `(access, last_n)` of a history policy.
#[must_use]
pub const fn history_text(h: HistoryAccess) -> (&'static str, Option<u32>) {
    match h {
        HistoryAccess::None => ("none", None),
        HistoryAccess::SinceJoined => ("since_joined", None),
        HistoryAccess::LastN(n) => ("last_n", Some(n)),
        HistoryAccess::Full => ("full", None),
    }
}

/// Parses a stored history policy.
pub fn parse_history(access: &str, last_n: Option<u32>) -> Option<HistoryAccess> {
    Some(match (access, last_n) {
        ("none", _) => HistoryAccess::None,
        ("since_joined", _) => HistoryAccess::SinceJoined,
        ("last_n", Some(n)) => HistoryAccess::LastN(n),
        ("full", _) => HistoryAccess::Full,
        _ => return None,
    })
}
