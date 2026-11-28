//! Available memory against the 512 MB design target (`hosting.md`, ADR-0015). The target
//! is unmeasured, so falling short is a warning, never a failure.

use super::Report;

/// The design target: a small text community within 512 MB (`MemoryMax=512M` in the unit).
pub(super) const TARGET_KIB: u64 = 512 * 1024;

/// `MemAvailable` from `/proc/meminfo`, in KiB.
pub(super) fn available_kib(meminfo: &str) -> Option<u64> {
    meminfo.lines().find_map(|line| {
        let rest = line.strip_prefix("MemAvailable:")?;
        let mut parts = rest.split_whitespace();
        let value = parts.next()?.parse().ok()?;
        matches!(parts.next(), Some("kB") | None).then_some(value)
    })
}

/// Reports `meminfo` (the text of `/proc/meminfo`, `None` when unreadable).
pub(super) fn check(meminfo: Option<&str>, report: &mut Report) {
    let Some(text) = meminfo else {
        report.warn("memory", "cannot read /proc/meminfo; check by hand");
        return;
    };
    let Some(kib) = available_kib(text) else {
        report.warn("memory", "no MemAvailable in /proc/meminfo; check by hand");
        return;
    };
    let mib = kib / 1024;
    if kib >= TARGET_KIB {
        report.ok(
            "memory",
            format!("{mib} MiB available (design target: 512 MB, unmeasured)"),
        );
    } else {
        report.warn(
            "memory",
            format!(
                "{mib} MiB available, under the 512 MB design target (unmeasured, ADR-0015): \
                 the host may run short"
            ),
        );
    }
}
