//! Shared helpers of the abuse tests: posting, counting refusals, reading alerts.
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use crate::support::{Client, Net};
use serde_json::{Value, json};
use zaun_community_protocol::ids::ChannelId;

/// Posts `content` in `ch`.
pub fn post(net: &mut Net, who: &mut Client, ch: ChannelId, content: &str) -> Value {
    who.call(net, "message.send", Some(ch), json!({ "content": content }))
}

/// Whether `r` is `RATE_LIMITED`.
pub fn limited(r: &Value) -> bool {
    r["ok"] == false && r["error"]["code"] == "RATE_LIMITED"
}

/// The refusal's `reason`, if any.
pub fn reason(r: &Value) -> Option<String> {
    r["error"]["reason"].as_str().map(str::to_owned)
}

/// The refusal's `retry_after_ms`.
pub fn wait_of(r: &Value) -> u64 {
    r["error"]["retry_after_ms"].as_u64().unwrap()
}

/// The `safety.alert` events `who` received (pulls first).
pub fn safety_alerts(net: &mut Net, who: &mut Client) -> Vec<Value> {
    who.pull(net);
    who.events_of("safety.alert")
}

/// Audit rows of `action` in the host's database.
pub fn audited(net: &Net, action: &str) -> i64 {
    crate::membership_kit::count(
        net,
        &format!("SELECT count(*) FROM audit_log WHERE action = '{action}'"),
    )
}
