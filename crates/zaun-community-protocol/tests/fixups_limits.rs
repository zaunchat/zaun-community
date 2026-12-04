//! Limits moved into `limits.rs` (specification §12): values, re-exports at the old sites,
//! and the checks that use them.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::command::{BodyError, Command};
use zaun_community_protocol::event::{Event, Parsed};
use zaun_community_protocol::limits;

const A: &str = "Kc9vQ1uN2mR8sT0pW4yZ6A";

fn parse(kind: &str, body: &Value) -> Result<Command, BodyError> {
    Command::parse(kind, &body.to_string()).and_then(|c| c.validate().map(|()| c))
}

#[test]
fn moved_limits_have_their_section_12_values() {
    assert_eq!(limits::ROTATIONS_PAGE, 4);
    assert_eq!(limits::BULK_DELETE_MAX, 1_000);
    assert_eq!(limits::COLOR_MAX, 0xFF_FFFF);
    assert_eq!(limits::NEWCOMER_WINDOW_MAX_S, 30 * 86_400);
    assert_eq!(limits::ACTIVITY_MAX, 128);
    assert_eq!(limits::REPORT_NOTE_MAX, 512);
    assert_eq!(limits::PAGE_SMALL, 100);
}

#[test]
fn old_sites_reexport_the_limits() {
    use zaun_community_protocol::command::{community, object, signal};
    assert_eq!(community::ROTATIONS_PAGE, limits::ROTATIONS_PAGE);
    assert_eq!(object::COLOR_MAX, limits::COLOR_MAX);
    assert_eq!(signal::ACTIVITY_MAX, limits::ACTIVITY_MAX);
    assert_eq!(
        zaun_community_protocol::event::BULK_DELETE_MAX,
        limits::BULK_DELETE_MAX
    );
}

#[test]
fn rotations_page_bounds_the_limit() {
    assert!(parse("community.rotations", &json!({"limit": 4})).is_ok());
    let err = parse("community.rotations", &json!({"limit": 5})).unwrap_err();
    assert!(matches!(err, BodyError::BadRequest { .. }), "{err:?}");
}

#[test]
fn role_colour_is_bounded_by_color_max() {
    let role = |color: u32| json!({"name": "r", "color": color});
    assert!(parse("role.create", &role(limits::COLOR_MAX)).is_ok());
    assert!(parse("role.create", &role(limits::COLOR_MAX + 1)).is_err());
}

#[test]
fn presence_activity_is_bounded_by_activity_max() {
    let presence = |n: usize| json!({"status": {"t": "online"}, "activity": {"type": "listening", "name": "a".repeat(n)}});
    assert!(parse("signal.presence", &presence(limits::ACTIVITY_MAX)).is_ok());
    assert!(parse("signal.presence", &presence(limits::ACTIVITY_MAX + 1)).is_err());
}

#[test]
fn bulk_delete_events_are_bounded() {
    let ids = |n: usize| json!({"message_ids": vec![A; n]}).to_string();
    let max = limits::BULK_DELETE_MAX;
    assert!(matches!(
        Event::parse("messages.bulk_deleted", &ids(max)),
        Ok(Parsed::Known(_))
    ));
    assert!(Event::parse("messages.bulk_deleted", &ids(max + 1)).is_err());
}

#[test]
fn page_small_covers_every_command_section_12_names() {
    for kind in [
        "message.history",
        "audit.list",
        "invite.list",
        "invite.uses",
        "member.bans",
        "membership.pending",
        "report.list",
    ] {
        let body = |limit: usize| {
            let mut b = json!({"limit": limit});
            if kind == "invite.uses" {
                b["invite_id"] = json!(A);
            }
            b
        };
        assert!(parse(kind, &body(limits::PAGE_SMALL)).is_ok(), "{kind}");
        assert!(
            parse(kind, &body(limits::PAGE_SMALL + 1)).is_err(),
            "{kind}"
        );
    }
}
