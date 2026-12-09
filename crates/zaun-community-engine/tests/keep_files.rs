//! `KEEP_FILES` (permissions §1.1, specification §8.5): keeping an upload, or a relay-only
//! attachment after the fact, needs the bit in the channel; only the owner and administrators
//! grant it; a host that keeps no files refuses both; kept files outlive the relay lifetime.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::relay_common;
use crate::support;

use relay_common::{column, config, post, uploaded};
use rusqlite::types::Value as Sql;
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_engine::AttachmentLimits;
use zaun_community_engine::transport::{Control, FileRef, Inbound};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::command::attachment::caption;
use zaun_community_protocol::command::object::UploadFailure;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::{AttachmentId, ChannelId, MemberId, RoleId};

const BYTES: &[u8] = b"a picture worth keeping";
const HOUR: u64 = 3_600_000;

fn net(keep: bool) -> Net {
    Net::with_config(config(AttachmentLimits {
        keep,
        ..AttachmentLimits::default()
    }))
}

fn kept_upload(net: &mut Net, who: &mut Client, ch: ChannelId) -> Value {
    who.call(
        net,
        "attachment.upload",
        Some(ch),
        json!({"name": "a.png", "size": BYTES.len(), "mime": "image/png",
            "sha3_256": zaun_community_protocol::b64::encode(&content_hash(BYTES)),
            "keep": true}),
    )
}

fn keep(net: &mut Net, who: &mut Client, ch: ChannelId, id: AttachmentId) -> Value {
    who.call(
        net,
        "attachment.keep",
        Some(ch),
        json!({"attachment_id": id}),
    )
}

fn member_override(m: MemberId, allow: P, deny: P) -> Value {
    json!({"set": [{"target": {"t": "member", "c": m}, "allow": allow.bits().to_string(),
        "deny": deny.bits().to_string()}], "remove": []})
}

fn missing(r: &Value) -> String {
    r["error"]["missing"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn without_keep_files_in_the_channel_keeping_is_refused_and_an_override_grants_or_denies_it() {
    let mut net = net(true);
    let mut f = community(&mut net, "Keep", 1);
    let ch = f.general;
    let id = uploaded(&mut net, &mut f.owner, ch, BYTES);
    post(&mut net, &mut f.owner, ch, &[id]);
    let r = kept_upload(&mut net, &mut f.members[0], ch);
    assert_eq!(
        (code(&r), missing(&r)),
        ("FORBIDDEN".into(), P::KEEP_FILES.bits().to_string())
    );
    let r = keep(&mut net, &mut f.members[0], ch, id);
    assert_eq!(
        (code(&r), missing(&r)),
        ("FORBIDDEN".into(), P::KEEP_FILES.bits().to_string())
    );
    // The owner allows it to the member in this channel.
    let m = f.members[0].member.unwrap();
    let allow = member_override(m, P::KEEP_FILES, P::empty());
    ok(&f
        .owner
        .call(&mut net, "channel.permissions.update", Some(ch), allow));
    ok(&kept_upload(&mut net, &mut f.members[0], ch));
    ok(&keep(&mut net, &mut f.members[0], ch, id));
    // A role granting it is overridden by a deny in the channel.
    let role = ok(&f.owner.call(
        &mut net,
        "role.create",
        None,
        json!({"name": "archivists", "permissions": P::KEEP_FILES.bits().to_string()}),
    ));
    let role: RoleId = serde_json::from_value(role["role_id"].clone()).unwrap();
    ok(&f.owner.call(
        &mut net,
        "member.roles.update",
        None,
        json!({"member_id": m, "add": [role], "remove": []}),
    ));
    let deny = member_override(m, P::empty(), P::KEEP_FILES);
    ok(&f
        .owner
        .call(&mut net, "channel.permissions.update", Some(ch), deny));
    let r = kept_upload(&mut net, &mut f.members[0], ch);
    assert_eq!(code(&r), "FORBIDDEN");
}

#[test]
fn only_the_owner_or_an_admin_grants_keep_files() {
    let mut net = net(true);
    let mut f = community(&mut net, "Grant", 2);
    let ch = f.general;
    // A moderator who manages roles and itself holds KEEP_FILES (the owner gave it).
    let mods = P::MANAGE_ROLES | P::KEEP_FILES | P::VIEW_CHANNEL;
    let low = ok(&f
        .owner
        .call(&mut net, "role.create", None, json!({"name": "low"})));
    let low: RoleId = serde_json::from_value(low["role_id"].clone()).unwrap();
    // The owner's new role goes above every other: the moderators sit above `low`.
    let r = ok(&f.owner.call(
        &mut net,
        "role.create",
        None,
        json!({"name": "mods", "permissions": mods.bits().to_string()}),
    ));
    let mods_role: RoleId = serde_json::from_value(r["role_id"].clone()).unwrap();
    let m0 = f.members[0].member.unwrap();
    ok(&f.owner.call(
        &mut net,
        "member.roles.update",
        None,
        json!({"member_id": m0, "add": [mods_role], "remove": []}),
    ));
    let admin_bits = P::ADMINISTRATOR.bits().to_string();
    // On a role below it, or in a channel override, the moderator cannot hand it out.
    let r = f.members[0].call(
        &mut net,
        "role.update",
        None,
        json!({"role_id": low, "permissions": P::KEEP_FILES.bits().to_string()}),
    );
    assert_eq!(
        (code(&r), missing(&r)),
        ("FORBIDDEN".into(), admin_bits.clone())
    );
    let m1 = f.members[1].member.unwrap();
    let r = f.members[0].call(
        &mut net,
        "channel.permissions.update",
        Some(ch),
        member_override(m1, P::KEEP_FILES, P::empty()),
    );
    assert_eq!((code(&r), missing(&r)), ("FORBIDDEN".into(), admin_bits));
    // An administrator can.
    let admin = ok(&f.owner.call(
        &mut net,
        "role.create",
        None,
        json!({"name": "admins", "permissions": P::ADMINISTRATOR.bits().to_string()}),
    ));
    let admin: RoleId = serde_json::from_value(admin["role_id"].clone()).unwrap();
    ok(&f.owner.call(
        &mut net,
        "member.roles.update",
        None,
        json!({"member_id": m0, "add": [admin], "remove": []}),
    ));
    ok(&f.members[0].call(
        &mut net,
        "role.update",
        None,
        json!({"role_id": low, "permissions": P::KEEP_FILES.bits().to_string()}),
    ));
    // And @everyone does not have it by default.
    let db = rusqlite::Connection::open(&net.path).unwrap();
    let everyone: i64 = db
        .query_row(
            "SELECT permissions FROM roles WHERE role_id = ?1",
            [RoleId::EVERYONE.as_bytes()],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!P::from_i64(everyone).contains(P::KEEP_FILES));
}

#[test]
fn a_host_that_keeps_no_files_refuses_every_keep() {
    let mut net = net(false);
    let mut f = community(&mut net, "NoKeep", 0);
    let ch = f.general;
    let id = uploaded(&mut net, &mut f.owner, ch, BYTES);
    post(&mut net, &mut f.owner, ch, &[id]);
    for r in [
        kept_upload(&mut net, &mut f.owner, ch),
        keep(&mut net, &mut f.owner, ch, id),
    ] {
        assert_eq!(code(&r), "FORBIDDEN");
        assert_eq!(r["error"]["reason"], "no_storage");
    }
    let w = net.connect("m").hello(&mut net, None);
    assert_eq!(w["attachments"]["keep"], false);
}

#[test]
fn keeping_a_relay_file_fetches_checks_and_stores_it_and_tells_the_channel() {
    let mut net = net(true);
    let mut f = community(&mut net, "Fetch", 1);
    let ch = f.general;
    let id = uploaded(&mut net, &mut f.members[0], ch, BYTES);
    post(&mut net, &mut f.members[0], ch, &[id]);
    net.transport.controls.clear();
    let answer = ok(&keep(&mut net, &mut f.owner, ch, id));
    assert_eq!(answer["availability"], "relay", "being fetched");
    let file = FileRef {
        community: f.genesis.community_id,
        attachment: id,
    };
    let fetch = net.transport.controls.iter().find_map(|c| match c {
        Control::FetchRelay { file: f, relay } if *f == file => Some(relay.clone()),
        _ => None,
    });
    assert_eq!(fetch.expect("fetched").size, BYTES.len() as u64);
    // Wrong bytes: it stays relay-only and the keeper hears why.
    net.feed(Inbound::FileReceived {
        file,
        size: BYTES.len() as u64,
        sha3_256: content_hash(b"other bytes"),
    });
    assert_eq!(column(&net, id, "state"), Sql::Text("relay".into()));
    f.owner.pull(&mut net);
    let told = f.owner.events_of("attachment.updated");
    assert_eq!(
        told.last().unwrap()["body"]["failure"],
        json!(UploadFailure::Mismatch)
    );
    // Again, with the right bytes: kept, its keys forgotten, the channel told, audited.
    ok(&keep(&mut net, &mut f.owner, ch, id));
    net.transport.controls.clear();
    net.feed(Inbound::FileReceived {
        file,
        size: BYTES.len() as u64,
        sha3_256: content_hash(BYTES),
    });
    assert_eq!(column(&net, id, "state"), Sql::Text("stored".into()));
    assert_eq!(column(&net, id, "relay_sender_sealed"), Sql::Null);
    assert!(net.transport.controls.contains(&Control::ForgetRelay(file)));
    f.members[0].pull(&mut net);
    let seen = f.members[0].events_of("attachment.updated");
    let last = seen.last().unwrap();
    assert_eq!(last["body"]["availability"], "stored");
    assert!(last["body"].get("expires_at").is_none(), "{last}");
    let audit = ok(&f
        .owner
        .call(&mut net, "audit.list", None, json!({"limit": 10})));
    assert!(audit.to_string().contains("attachment.keep"), "{audit}");
    // `attachment.keep` is a known action, so the audit log filters by it (§8.8).
    let only = ok(&f.owner.call(
        &mut net,
        "audit.list",
        None,
        json!({"limit": 10, "action": "attachment.keep"}),
    ));
    assert!(only.to_string().contains("attachment.keep"), "{only}");
}

#[test]
fn a_kept_file_outlives_the_relay_lifetime() {
    let mut net = net(true);
    let mut f = community(&mut net, "Forever", 1);
    let ch = f.general;
    let body = ok(&kept_upload(&mut net, &mut f.owner, ch));
    let id: AttachmentId = serde_json::from_value(body["attachment_id"].clone()).unwrap();
    net.feed(Inbound::FileOffered {
        from: f.owner.tref.clone(),
        offer: "o".into(),
        caption: caption(id),
        size: BYTES.len() as u64,
    });
    let file = FileRef {
        community: f.genesis.community_id,
        attachment: id,
    };
    net.feed(Inbound::FileReceived {
        file,
        size: BYTES.len() as u64,
        sha3_256: content_hash(BYTES),
    });
    post(&mut net, &mut f.owner, ch, &[id]);
    net.advance(30 * 24 * HOUR);
    let got = ok(&f.members[0].call(
        &mut net,
        "attachment.download",
        Some(ch),
        json!({"attachment_id": id}),
    ));
    assert_eq!(got["availability"], "stored");
    assert!(got.get("expires_at").is_none());
}

#[test]
fn a_kept_file_is_announced_only_to_members_who_may_read_its_message() {
    let mut net = net(true);
    let mut f = community(&mut net, "Private", 0);
    let ch = f.general;
    let link = support::invite(&mut net, &mut f.owner);
    net.clock.advance(1_000);
    let id = uploaded(&mut net, &mut f.owner, ch, BYTES);
    post(&mut net, &mut f.owner, ch, &[id]);
    ok(&f.owner.call(
        &mut net,
        "channel.update",
        Some(ch),
        json!({ "history": { "t": "since_joined" } }),
    ));
    net.clock.advance(1_000);
    let mut late = net.connect("late");
    ok(&late.redeem(&mut net, f.genesis.community_id, &link, "late"));
    ok(&keep(&mut net, &mut f.owner, ch, id));
    net.feed(Inbound::FileReceived {
        file: FileRef {
            community: f.genesis.community_id,
            attachment: id,
        },
        size: BYTES.len() as u64,
        sha3_256: content_hash(BYTES),
    });
    for who in [&mut f.owner, &mut late] {
        who.pull(&mut net);
    }
    let kept = |c: &Client| {
        c.events_of("attachment.updated")
            .iter()
            .any(|e| e["body"]["availability"] == "stored")
    };
    assert!(kept(&f.owner), "the owner may read the message");
    assert!(
        !kept(&late),
        "a member who joined after it learns nothing of its file"
    );
    let page = ok(&late.call(
        &mut net,
        "sync.events",
        None,
        json!({"stream": "member", "after": 0, "limit": 50}),
    ));
    assert!(!page.to_string().contains("attachment.updated"), "{page}");
}

#[test]
fn a_keep_cut_short_by_a_restart_ends_and_may_be_asked_again() {
    let mut net = net(true);
    let mut f = community(&mut net, "Restart", 0);
    let ch = f.general;
    let id = uploaded(&mut net, &mut f.owner, ch, BYTES);
    post(&mut net, &mut f.owner, ch, &[id]);
    ok(&keep(&mut net, &mut f.owner, ch, id));
    assert_eq!(column(&net, id, "accepted"), Sql::Integer(1));
    net.restart();
    assert_eq!(column(&net, id, "accepted"), Sql::Integer(0));
    assert_eq!(column(&net, id, "keeper_id"), Sql::Null);
    f.owner.hello(&mut net, Some(f.genesis.community_id));
    net.transport.controls.clear();
    ok(&keep(&mut net, &mut f.owner, ch, id));
    assert!(
        net.transport
            .controls
            .iter()
            .any(|c| matches!(c, Control::FetchRelay { .. })),
        "fetched again"
    );
}

#[test]
fn a_timed_out_member_is_told_so_when_it_keeps() {
    let mut net = net(true);
    let mut f = community(&mut net, "Timeout", 1);
    let ch = f.general;
    let id = uploaded(&mut net, &mut f.owner, ch, BYTES);
    post(&mut net, &mut f.owner, ch, &[id]);
    let m = f.members[0].member.unwrap();
    let allow = member_override(m, P::KEEP_FILES, P::empty());
    ok(&f
        .owner
        .call(&mut net, "channel.permissions.update", Some(ch), allow));
    let until = net.clock_now() + HOUR;
    ok(&f.owner.call(
        &mut net,
        "member.timeout",
        None,
        json!({"member_id": m, "until": until}),
    ));
    let r = keep(&mut net, &mut f.members[0], ch, id);
    assert_eq!(code(&r), "TIMED_OUT", "{r}");
}
