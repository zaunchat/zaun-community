//! Enumerations shared by permissions, wire bodies and the engine.
//!
//! JSON form (specification §7): `{"t":"<variant>"}` for unit variants and
//! `{"t":"<variant>","c":<content>}` otherwise, snake_case names.

use serde::{Deserialize, Serialize};

/// A member's lifecycle state (specification §6.4, ADR-0016). Independent of roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "t", content = "c", rename_all = "snake_case")]
pub enum MembershipState {
    /// Awaiting approval; may only read the community summary and leave.
    Pending,
    /// Admitted with the admission policy's newcomer restrictions.
    Probation,
    /// A full member.
    Active,
    /// Temporarily removed from participation; keeps the binding.
    Suspended,
    /// Banned; the binding is revoked.
    Banned,
    /// Left or kicked.
    Left,
}

impl MembershipState {
    /// Whether the member holds a live binding (may issue at least some commands).
    #[must_use]
    pub const fn is_bound(self) -> bool {
        matches!(
            self,
            Self::Pending | Self::Probation | Self::Active | Self::Suspended
        )
    }

    /// Whether the member counts as admitted (receives channel events if permitted).
    #[must_use]
    pub const fn is_admitted(self) -> bool {
        matches!(self, Self::Probation | Self::Active)
    }
}

/// How much channel history a member may read (ADR-0014, specification §8.2, §10.6).
/// Stamped on each message at send time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(tag = "t", content = "c", rename_all = "snake_case")]
pub enum HistoryAccess {
    /// Only messages sent while the member can see the channel live.
    None,
    /// Messages sent after the member gained access.
    SinceJoined,
    /// The last `n` messages before the member gained access (1 ≤ n ≤ 10 000), then live.
    LastN(u32),
    /// Everything.
    #[default]
    Full,
}

/// How accepted channel-stream events travel (ADR-0009, specification §9.1, Appendix A).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(tag = "t", content = "c", rename_all = "snake_case")]
pub enum DistributionMode {
    /// One SimpleX message per recipient over each member's control connection (v1).
    #[default]
    DirectSimplex,
    /// A native SimpleX public channel via chat relays. Experimental (ADR-0010).
    NativePublicChannel,
}

/// The kind of a channel (permissions §1.3, specification §8.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "t", content = "c", rename_all = "snake_case")]
pub enum ChannelKind {
    /// Groups channels; its overrides apply to synced children.
    Category,
    /// Text chat.
    Text,
    /// Text chat where `@everyone` cannot post by default.
    Announcement,
    /// Reserved: forum posts (future).
    Forum,
    /// Reserved: voice (future); has text chat.
    Voice,
    /// Reserved: stage (future); has text chat.
    Stage,
    /// A direct-message channel between one bot and one member (§8.15); only its two
    /// participants can see it, whatever their roles.
    Dm,
}

/// Who sees that someone is typing in a channel (`typing`, specification §8.2, §10.5).
/// A plain JSON string, as the specification writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TypingMode {
    /// `signal.typing` names the members typing (the default).
    #[default]
    Named,
    /// `signal.typing` carries only how many are typing (1, 2, or 3 for "several"), never who.
    Anonymous,
    /// The host drops typing signals in the channel; clients do not send them.
    Off,
}

impl TypingMode {
    /// Whether this is the default, [`TypingMode::Named`].
    #[must_use]
    pub const fn is_named(&self) -> bool {
        matches!(self, Self::Named)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_forms_match_the_specification() {
        let cases = [
            (
                serde_json::to_string(&HistoryAccess::None).unwrap(),
                r#"{"t":"none"}"#,
            ),
            (
                serde_json::to_string(&HistoryAccess::SinceJoined).unwrap(),
                r#"{"t":"since_joined"}"#,
            ),
            (
                serde_json::to_string(&HistoryAccess::LastN(50)).unwrap(),
                r#"{"t":"last_n","c":50}"#,
            ),
            (
                serde_json::to_string(&DistributionMode::DirectSimplex).unwrap(),
                r#"{"t":"direct_simplex"}"#,
            ),
            (
                serde_json::to_string(&MembershipState::Probation).unwrap(),
                r#"{"t":"probation"}"#,
            ),
            (
                serde_json::to_string(&ChannelKind::Announcement).unwrap(),
                r#"{"t":"announcement"}"#,
            ),
        ];
        for (got, want) in cases {
            assert_eq!(got, want);
        }
        assert_eq!(
            serde_json::from_str::<HistoryAccess>(r#"{"t":"last_n","c":7}"#).unwrap(),
            HistoryAccess::LastN(7)
        );
        assert!(serde_json::from_str::<MembershipState>(r#"{"t":"owner"}"#).is_err());
        assert_eq!(
            serde_json::to_string(&TypingMode::Anonymous).unwrap(),
            r#""anonymous""#
        );
        assert!(serde_json::from_str::<TypingMode>(r#""secret""#).is_err());
    }
}
