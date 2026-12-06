//! Option values `bot` checks as it reads them: capabilities, ids and package paths.

use crate::cli::args::command::{ArgError, err};
use crate::config::valid_host;

/// Capabilities `--grant` and `--capabilities` may name.
const CAPABILITIES: &[&str] = &[
    "message_content",
    "members",
    "presence",
    "timers",
    "attachments",
    "voice",
    "dms",
];

/// A permission name (`SEND_MESSAGES`), a capability name, `storage:<MiB>`,
/// `network:<host>` or `local_network:<host:port>`.
fn capability(cap: &str) -> Result<String, ArgError> {
    let ok = CAPABILITIES.contains(&cap)
        || zaun_community_protocol::bits::Permissions::from_name(cap).is_some()
        || cap
            .strip_prefix("storage:")
            .is_some_and(|n| n.parse::<u32>().is_ok())
        || cap.strip_prefix("network:").is_some_and(valid_host)
        || cap
            .strip_prefix("local_network:")
            .is_some_and(zaun_community_protocol::command::object::local_address_ok);
    if ok {
        Ok(cap.to_owned())
    } else {
        err(format!("unknown capability {cap:?}"))
    }
}

pub(super) fn list(value: &str) -> Result<Vec<String>, ArgError> {
    value
        .split(',')
        .filter(|s| !s.is_empty())
        .map(capability)
        .collect()
}

/// A base64url bot (22 characters) or community (43) id, which may start with `-`: one in
/// 64 does, and no option is that long without a second `-`.
pub(super) fn looks_like_id(arg: &str) -> bool {
    matches!(arg.len(), 22 | 43)
        && !arg.starts_with("--")
        && arg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A package path made absolute, since the host resolves it from its own directory; URLs
/// stay as they are.
pub(super) fn source_path(source: String) -> String {
    if source.contains("://") {
        return source;
    }
    std::path::absolute(&source).map_or(source, |p| p.to_string_lossy().into_owned())
}
