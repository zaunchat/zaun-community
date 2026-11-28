//! Classification of command `type` strings (specification §8.11, §13).

use super::Command;

/// The reserved governance commands of §8.11: answered with `UNSUPPORTED_FEATURE`.
pub const RESERVED_COMMANDS: &[&str] = &[
    "automod.rule.create",
    "automod.rule.update",
    "automod.rule.delete",
    "automod.rule.list",
    "verification.request",
    "verification.complete",
];

/// Reserved `type` namespaces of §13 (prefixes including the dot): answered with
/// `UNSUPPORTED_COMMAND`; v1 clients ignore events in them.
///
/// SPEC: `signal.*` is reserved only "beyond §10.5", so `signal.typing` and
/// `signal.presence` are known commands and every other `signal.` name is reserved.
pub const RESERVED_NAMESPACES: &[&str] = &[
    "voice.",
    "media.",
    "thread.",
    "forum.",
    "bot.",
    "command.",
    "webhook.",
    "emoji.",
    "sticker.",
    "event.",
    "signal.",
    "automod.",
    "verification.",
    "directory.",
    "migration.",
    "e2ee.",
];

/// What a command `type` string is to a v1 host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeClass {
    /// A v1 command ([`Command::NAMES`]).
    Known,
    /// A named reserved command (§8.11): `UNSUPPORTED_FEATURE{feature: type}`.
    ReservedNamed,
    /// In a reserved namespace (§13): `UNSUPPORTED_COMMAND`.
    ReservedNamespace,
    /// Anything else: `UNSUPPORTED_COMMAND`.
    Unknown,
}

/// Classifies a command `type`. Exact, case-sensitive matching.
#[must_use]
pub fn classify(type_: &str) -> TypeClass {
    if Command::NAMES.contains(&type_) {
        TypeClass::Known
    } else if RESERVED_COMMANDS.contains(&type_) {
        TypeClass::ReservedNamed
    } else if RESERVED_NAMESPACES.iter().any(|ns| type_.starts_with(ns)) {
        TypeClass::ReservedNamespace
    } else {
        TypeClass::Unknown
    }
}

/// The largest command envelope for `type_` in bytes (§12): `max_frame` for
/// `community.create` and `community.descriptor.publish`, else 65 536.
#[must_use]
pub fn max_envelope(type_: &str) -> usize {
    match type_ {
        "community.create" | "community.descriptor.publish" => crate::limits::MAX_FRAME,
        _ => crate::limits::MAX_COMMAND,
    }
}
