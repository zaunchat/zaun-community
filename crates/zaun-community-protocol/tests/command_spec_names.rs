//! The command and event names in the specification's tables match the crate's, both ways.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;

use zaun_community_protocol::command::object::Stream;
use zaun_community_protocol::command::{
    BodyError, Command, RESERVED_COMMANDS, TypeClass, classify,
};
use zaun_community_protocol::event::Event;

/// The design documents are kept out of the published repository; without them the
/// document checks are skipped.
fn spec() -> Option<String> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/community-protocol/specification.md"
    );
    let text = std::fs::read_to_string(path).ok();
    if text.is_none() {
        eprintln!("{path} not present; skipped");
    }
    text
}

fn section<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
    let start = text.find(from).expect(from);
    let end = start + text[start..].find(to).expect(to);
    &text[start..end]
}

/// Backticked names in the first cell of each table row; `a.b.c\|d` expands to `a.b.c`, `a.b.d`.
fn first_cell_names(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in text.lines().filter(|l| l.starts_with("| `")) {
        let line = line.replace("\\|", "\u{1}");
        let cell = line.split('|').nth(1).unwrap();
        for quoted in cell.split('`').skip(1).step_by(2) {
            let mut parts = quoted.split('\u{1}');
            let first = parts.next().unwrap().to_owned();
            let stem = first.rsplit_once('.').map(|(s, _)| s.to_owned()).unwrap();
            names.push(first);
            names.extend(parts.map(|alt| format!("{stem}.{alt}")));
        }
    }
    names
}

#[test]
fn every_section_8_command_is_known_and_vice_versa() {
    let Some(spec) = spec() else { return };
    let commands = section(&spec, "\n## 8. ", "\n### 8.11 ");
    let reserved = section(&spec, "\n### 8.11 ", "\n### 8.12 ");
    let voice = section(&spec, "\n### 8.12 ", "\n## 9. ");
    let mut listed: BTreeSet<String> = first_cell_names(commands).into_iter().collect();
    listed.extend(first_cell_names(voice));
    assert_eq!(
        listed.len(),
        109,
        "§8.1–§8.10 and §8.12–§8.15 command rows changed: {listed:?}"
    );
    for name in &listed {
        assert_eq!(classify(name), TypeClass::Known, "{name}");
    }
    // SPEC: signal.typing and signal.presence are commands (§7.3, §10.5) without a §8 row.
    let extra = ["signal.typing", "signal.presence"];
    for name in Command::NAMES {
        assert!(
            listed.contains(*name) || extra.contains(name),
            "{name} is not in §8"
        );
    }
    assert_eq!(Command::NAMES.len(), listed.len() + extra.len());
    let reserved: BTreeSet<String> = first_cell_names(reserved).into_iter().collect();
    let crate_reserved: BTreeSet<String> =
        RESERVED_COMMANDS.iter().map(|s| (*s).to_owned()).collect();
    assert_eq!(reserved, crate_reserved);
    for name in &reserved {
        assert_eq!(classify(name), TypeClass::ReservedNamed);
        assert_eq!(
            Command::parse(name, "{}"),
            Err(BodyError::UnsupportedFeature {
                feature: name.clone()
            })
        );
    }
}

#[test]
fn every_section_9_2_event_is_known_and_vice_versa() {
    let Some(spec) = spec() else { return };
    let catalogue = section(&spec, "\n### 9.2 ", "\n### 9.3 ");
    let listed: Vec<String> = first_cell_names(catalogue);
    let set: BTreeSet<&str> = listed.iter().map(String::as_str).collect();
    assert_eq!(set.len(), listed.len());
    let known: BTreeSet<&str> = Event::NAMES.iter().copied().collect();
    assert_eq!(set, known);
    assert_eq!(known.len(), 56);
    // The stream column agrees with the crate's primary stream.
    for line in catalogue.lines().filter(|l| l.starts_with("| `")) {
        let column = line.split('|').nth(2).unwrap().trim();
        for name in first_cell_names(line) {
            let streams = Event::streams_of(&name).unwrap();
            assert_eq!(streams[0].as_str(), column, "{name}");
        }
    }
    assert_eq!(
        Event::streams_of("member.roles_updated"),
        Some(&[Stream::Member, Stream::Live][..])
    );
}

#[test]
fn names_round_trip_through_parse() {
    let samples = [
        ("community.get", "{}"),
        ("community.leave", "{}"),
        ("sync.ack", r#"{"member":0,"channels":[]}"#),
    ];
    for (name, body) in samples {
        assert_eq!(Command::parse(name, body).unwrap().name(), name);
    }
}

#[test]
fn reserved_namespaces_and_unknown_types() {
    for name in [
        "voice.mute",
        "thread.create",
        "signal.voice_activity",
        "e2ee.welcome",
        "directory.submit",
    ] {
        assert_eq!(classify(name), TypeClass::ReservedNamespace, "{name}");
        assert_eq!(
            Command::parse(name, "{}"),
            Err(BodyError::UnsupportedCommand)
        );
    }
    for name in [
        "member.join",
        "member.leave",
        "moderation.lockdown.update",
        "Message.send",
        "",
        "events",
        "response",
    ] {
        assert_eq!(classify(name), TypeClass::Unknown, "{name}");
        assert_eq!(
            Command::parse(name, "{}"),
            Err(BodyError::UnsupportedCommand)
        );
    }
    assert_eq!(classify("signal.typing"), TypeClass::Known);
}
