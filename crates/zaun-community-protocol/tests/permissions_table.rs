//! The command table against the specification's §8 tables (parsed at test time).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::path::Path;

use zaun_community_protocol::permissions::{Access, TABLE, commands, required};

/// The design documents are kept out of the published repository; without them the
/// document checks are skipped.
fn spec() -> Option<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/community-protocol/specification.md");
    let text = std::fs::read_to_string(&path).ok();
    if text.is_none() {
        eprintln!("{} not present; skipped", path.display());
    }
    text
}

fn section<'a>(text: &'a str, start: &str, end: &str) -> &'a str {
    let from = text.find(start).expect("section start");
    let to = from + text[from..].find(end).expect("section end");
    &text[from..to]
}

/// The first cell of a markdown table row, honouring `\|` escapes.
fn first_cell(line: &str) -> &str {
    let body = line.trim().trim_start_matches('|');
    let bytes = body.as_bytes();
    let end = (0..bytes.len())
        .find(|&i| bytes[i] == b'|' && (i == 0 || bytes[i - 1] != b'\\'))
        .unwrap_or(bytes.len());
    body[..end].trim()
}

/// Expands `` `automod.rules.create\|update` `` into both full names.
fn names(cell: &str) -> Vec<String> {
    let mut out = Vec::new();
    for span in cell.split('`').skip(1).step_by(2) {
        let mut alts = span.split("\\|");
        let first = alts.next().unwrap().to_owned();
        let prefix = first.rsplit_once('.').map(|(p, _)| p.to_owned()).unwrap();
        out.extend(alts.map(|a| format!("{prefix}.{a}")));
        out.push(first);
    }
    out
}

/// Every command named in the first column of a §8 table whose header cell is `Command`.
fn section8_commands() -> Option<BTreeSet<String>> {
    let text = spec()?;
    let mut out = BTreeSet::new();
    let mut in_table = false;
    for line in section(&text, "## 8. Commands", "## 9. Events").lines() {
        if !line.starts_with('|') {
            in_table = false;
            continue;
        }
        let cell = first_cell(line);
        if cell == "Command" {
            in_table = true;
        } else if in_table && !cell.starts_with("---") {
            out.extend(names(cell));
        }
    }
    Some(out)
}

/// The ephemeral signals of §10.5, which are commands without a §8 row.
fn signal_commands() -> Option<BTreeSet<String>> {
    let text = spec()?;
    let s = section(&text, "### 10.5", "### 10.6");
    let signals = s
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|span| span.starts_with("signal."))
        .map(|span| span.split_whitespace().next().unwrap().to_owned())
        .collect();
    Some(signals)
}

#[test]
fn parser_finds_the_whole_command_list() {
    let (Some(s8), Some(signals)) = (section8_commands(), signal_commands()) else {
        return;
    };
    assert!(s8.len() >= 60, "only {} commands parsed: {s8:?}", s8.len());
    for name in [
        "session.hello",
        "automod.rules.list",
        "verification.complete",
        "audit.list",
    ] {
        assert!(s8.contains(name), "{name} missing from {s8:?}");
    }
    assert_eq!(
        signals,
        BTreeSet::from(["signal.typing".to_owned(), "signal.presence".to_owned()])
    );
}

#[test]
fn every_specification_command_has_a_requirement() {
    let Some(s8) = section8_commands() else {
        return;
    };
    let missing: Vec<_> = s8.into_iter().filter(|c| required(c).is_none()).collect();
    assert!(missing.is_empty(), "no table entry for {missing:?}");
}

#[test]
fn every_table_entry_is_a_specification_command() {
    let (Some(s8), Some(signals)) = (section8_commands(), signal_commands()) else {
        return;
    };
    let known: BTreeSet<_> = s8.into_iter().chain(signals).collect();
    let extra: Vec<_> = commands().filter(|c| !known.contains(*c)).collect();
    assert!(extra.is_empty(), "not in the specification: {extra:?}");
}

#[test]
fn table_has_no_duplicates() {
    let set: BTreeSet<_> = commands().collect();
    assert_eq!(set.len(), TABLE.len());
}

#[test]
fn permissions_md_only_names_are_not_commands() {
    for name in ["member.join", "member.leave", "moderation.lockdown.update"] {
        assert!(required(name).is_none(), "{name}");
    }
}

#[test]
fn reserved_rows_are_exactly_section_8_11() {
    let Some(text) = spec() else { return };
    let mut reserved = BTreeSet::new();
    // §8.12 (voice) follows the reserved section.
    for line in section(&text, "### 8.11", "### 8.12").lines() {
        if line.starts_with("| `") {
            reserved.extend(names(first_cell(line)));
        }
    }
    let table: BTreeSet<_> = TABLE
        .iter()
        .filter(|(_, r)| r.reserved)
        .map(|(n, _)| (*n).to_owned())
        .collect();
    assert_eq!(reserved, table);
}

#[test]
fn unbound_rows_match_the_unbound_commands() {
    let unbound: BTreeSet<_> = TABLE
        .iter()
        .filter(|(_, r)| r.access == Access::Unbound)
        .map(|(n, _)| *n)
        .collect();
    assert_eq!(
        unbound,
        BTreeSet::from([
            "community.create",
            "invite.redeem",
            "membership.request",
            "migration.reauth"
        ])
    );
}
