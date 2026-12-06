//! Admission defaults shared by the membership handlers and the membership timers.

/// The `probation_activity_min` of a preset (`admission_policy.preset`) when the policy JSON
/// holds none.
// SPEC: governance.md's preset table gives no activity minimum; §8.9's `medium` example uses
// 3. Inactive time alone never unlocks permissions (ADR-0016 §3), so every preset with a
// probation period requires some activity.
#[must_use]
pub fn default_activity(preset: &str) -> u32 {
    match preset {
        "none" => 0,
        "low" => 1,
        "high" => 5,
        "highest" => 10,
        _ => 3,
    }
}
