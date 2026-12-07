//! What a bot asks for, in plain words, for the operator to read before granting it
//! (ADR-0019: "the grant review says so in those words").

use serde_json::Value;
use zaun_community_protocol::bits::Permissions;

const MIB: u64 = 1 << 20;

/// The lines describing a manifest's request (specification §8.13 `Manifest`): name and
/// version, each permission bit by name, and each capability. Unknown permission bits are
/// called out, never hidden.
#[must_use]
pub fn describe(manifest: &Value) -> Vec<String> {
    let text = |k: &str| manifest.get(k).and_then(Value::as_str).unwrap_or("?");
    let mut out = vec![format!(
        "{} {} ({})",
        text("name"),
        text("version"),
        text("app_id")
    )];
    let bits = manifest
        .get("permissions")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<u64>().ok())
        .map_or_else(Permissions::empty, Permissions::from_bits_retain);
    if bits.is_empty() {
        out.push("permissions: none".to_owned());
    } else {
        let names: Vec<&str> = bits.iter_names().map(|(name, _)| name).collect();
        out.push(format!("permissions: {}", names.join(", ")));
        let unknown = bits.difference(Permissions::KNOWN);
        if !unknown.is_empty() {
            out.push(format!(
                "  and permission bits this host does not know ({}): it will refuse them",
                unknown.bits()
            ));
        }
    }
    let caps = manifest.get("capabilities").cloned().unwrap_or(Value::Null);
    out.extend(capabilities(&caps));
    out
}

fn capabilities(caps: &Value) -> Vec<String> {
    let on = |k: &str| caps.get(k).and_then(Value::as_bool).unwrap_or(false);
    let mut out = Vec::new();
    if on("message_content") {
        out.push(
            "can read every message in the channels it can see (not only messages that \
             mention it)"
                .to_owned(),
        );
    } else {
        out.push("reads only messages that mention it or reply to it".to_owned());
    }
    if on("members") {
        out.push("can list every member of the community".to_owned());
    }
    if on("presence") {
        out.push("sees who is online and their activity".to_owned());
    }
    if on("timers") {
        out.push("can run on a schedule, without anyone using it".to_owned());
    }
    if on("attachments") {
        out.push("can upload files to its messages".to_owned());
    }
    if on("dms") {
        out.push(
            "can send direct messages to members who allow them, and receives theirs".to_owned(),
        );
    }
    if on("review") {
        out.push(
            "READS EVERY POST AND EDIT BEFORE ANYONE ELSE in the channels it can see, \
             moderators' and the owner's included, and can block it or report it"
                .to_owned(),
        );
    }
    let storage = caps
        .get("storage_bytes")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if storage > 0 {
        out.push(format!(
            "stores up to {} MiB of its own data",
            storage.div_ceil(MIB)
        ));
    }
    let hosts: Vec<&str> = caps
        .get("network")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let local: Vec<&str> = caps
        .get("local_network")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if !local.is_empty() {
        out.push(format!(
            "can reach servers next to this host: {} (plain http allowed, private addresses \
             included), only if [bots] local_network_allow_list lists them",
            local.join(", ")
        ));
    }
    if hosts.is_empty() {
        out.push("no internet access".to_owned());
    } else {
        out.push(format!(
            "can contact {} over the internet (they will see this host's network address)",
            hosts.join(", ")
        ));
        if on("message_content") {
            out.push(
                "WARNING: it can read messages and reach the internet, so it could send \
                 what it reads to those hosts"
                    .to_owned(),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::describe;

    #[test]
    fn a_request_reads_in_plain_words() {
        let lines = describe(&json!({
            "app_id": "org.example.poll", "name": "Poll", "version": "1.2.0",
            "permissions": ((1u64 << 16) | (1 << 63)).to_string(),
            "capabilities": {"message_content": true, "storage_bytes": 5_000_000,
                             "network": ["api.example.org"], "review": true}
        }));
        let all = lines.join("\n");
        assert!(all.starts_with("Poll 1.2.0 (org.example.poll)"));
        assert!(all.contains("permissions: SEND_MESSAGES"));
        assert!(all.contains("does not know"));
        assert!(all.contains("can read every message"));
        assert!(all.contains("stores up to 5 MiB"));
        assert!(all.contains("api.example.org") && all.contains("WARNING"));
        assert!(
            all.contains("BEFORE ANYONE ELSE"),
            "the review grant is spelled out"
        );
        let quiet =
            describe(&json!({"name": "Ping", "permissions": "0", "capabilities": {}})).join("\n");
        assert!(quiet.contains("permissions: none") && quiet.contains("no internet access"));
        assert!(quiet.contains("reads only messages that mention it"));
    }
}
