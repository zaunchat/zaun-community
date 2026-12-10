//! `member.list`'s `query` and `role_id` (specification §8.3), and `community.get`'s
//! `member_count` and decoded descriptor fields (§8.1).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::seed_role;
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{MemberId, RoleId};

fn list(net: &mut Net, by: &mut Client, body: Value) -> Value {
    by.call(net, "member.list", None, body)
}

fn names(page: &Value) -> Vec<String> {
    page["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["display_name"].as_str().unwrap().to_owned())
        .collect()
}

fn rename(net: &mut Net, who: &mut Client, name: &str) {
    ok(&who.call(
        net,
        "member.update",
        None,
        json!({ "member_id": who.member.unwrap(), "display_name": name }),
    ));
}

#[test]
fn query_keeps_display_names_starting_with_it_ignoring_case() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Query", 4);
    rename(&mut net, &mut f.members[0], "Ålice");
    rename(&mut net, &mut f.members[1], "ålex");
    rename(&mut net, &mut f.members[2], "Bob");
    rename(&mut net, &mut f.members[3], "Carl ålex");
    let reader = &mut f.members[2];
    let mut got = names(&ok(&list(
        &mut net,
        reader,
        json!({ "limit": 200, "query": "ÅL" }),
    )));
    got.sort();
    assert_eq!(got, ["Ålice", "ålex"]);
    assert_eq!(
        names(&ok(&list(
            &mut net,
            reader,
            json!({ "limit": 10, "query": "bob" })
        ))),
        ["Bob"]
    );
    assert!(
        names(&ok(&list(
            &mut net,
            reader,
            json!({ "limit": 10, "query": "z" })
        )))
        .is_empty()
    );
    // Paged by one: each page one match, `next` the last one shown.
    let first = ok(&list(
        &mut net,
        reader,
        json!({ "limit": 1, "query": "ål" }),
    ));
    assert_eq!(names(&first).len(), 1);
    let next = first["next"].clone();
    assert_eq!(next, first["members"][0]["member_id"]);
    let second = ok(&list(
        &mut net,
        reader,
        json!({ "limit": 1, "query": "ål", "after": next }),
    ));
    assert_eq!(names(&second).len(), 1);
    assert!(second.get("next").is_none(), "{second}");
    let mut both = [names(&first), names(&second)].concat();
    both.sort();
    assert_eq!(both, ["Ålice", "ålex"]);
    // And in join order (both joined within the same millisecond here, so the tie is by
    // id: compare as a set).
    let joined = ok(&list(
        &mut net,
        reader,
        json!({ "limit": 10, "query": "Ål", "order": "joined" }),
    ));
    let mut joined = names(&joined);
    joined.sort();
    assert_eq!(joined, ["Ålice", "ålex"]);
    // Out of bounds.
    for bad in [json!(""), json!("x".repeat(33))] {
        let resp = list(&mut net, reader, json!({ "limit": 1, "query": bad }));
        assert!(
            ["BAD_REQUEST", "PAYLOAD_TOO_LARGE"].contains(&code(&resp).as_str()),
            "{resp}"
        );
    }
}

#[test]
fn role_id_keeps_its_holders_and_combines_with_query() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Roles", 3);
    let c = f.genesis.community_id;
    let role = seed_role(&net, c, f.members[0].member, P::empty(), 1);
    admin_common::raw(&net)
        .execute(
            "INSERT INTO member_roles (community_id, member_id, role_id) VALUES (?1, ?2, ?3)",
            rusqlite::params![
                c.as_bytes(),
                f.members[2].member.unwrap().as_bytes(),
                role.as_bytes()
            ],
        )
        .unwrap();
    let reader = &mut f.members[1];
    let page = ok(&list(
        &mut net,
        reader,
        json!({ "limit": 10, "role_id": role }),
    ));
    let got: Vec<MemberId> = page["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| serde_json::from_value(m["member_id"].clone()).unwrap())
        .collect();
    let mut want = vec![f.members[0].member.unwrap(), f.members[2].member.unwrap()];
    want.sort();
    assert_eq!(got, want);
    let joined = ok(&list(
        &mut net,
        &mut f.members[1],
        json!({ "limit": 1, "role_id": role, "order": "joined" }),
    ));
    // The holders may join within one millisecond (ties go by id): one of them, and `next`
    // names it.
    let first: MemberId =
        serde_json::from_value(joined["members"][0]["member_id"].clone()).unwrap();
    assert!(want.contains(&first), "{joined}");
    assert_eq!(joined["next"], json!(first));
    // With a query: only holders whose name matches ("member 2").
    let both = ok(&list(
        &mut net,
        &mut f.members[1],
        json!({ "limit": 10, "role_id": role, "query": "MEMBER 2" }),
    ));
    assert_eq!(names(&both), ["member 2"]);
    let everyone = list(
        &mut net,
        &mut f.members[1],
        json!({ "limit": 10, "role_id": RoleId::EVERYONE }),
    );
    assert_eq!(code(&everyone), "BAD_REQUEST");
    assert_eq!(everyone["error"]["field"], "role_id");
    let unknown = list(
        &mut net,
        &mut f.members[1],
        json!({ "limit": 10, "role_id": RoleId::random().unwrap() }),
    );
    assert_eq!(code(&unknown), "NOT_FOUND");
}

#[test]
fn community_get_counts_admitted_members_and_decodes_the_descriptor() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Counted", 3);
    let info = ok(&f.members[0].call(&mut net, "community.get", None, json!({})));
    // The owner and three members.
    assert_eq!(info["member_count"], 4);
    assert_eq!(info["community_id"], json!(f.genesis.community_id));
    assert_eq!(info["name"], "Counted");
    assert!(info.get("description").is_none() && info.get("rules").is_none());
    assert!(info.get("icon").is_none(), "{info}");
    // A new revision's fields, decoded.
    let root = admin_common::Root::of(&f.genesis);
    let (_, next) = root.revise(net.clock_now(), |d| {
        d.name = "Renamed".into();
        d.description = Some("A place".into());
        d.languages = vec!["en".into(), "ar".into()];
        d.categories = vec!["gaming".into()];
        d.rules = vec!["Be kind".into(), "No spam".into()];
    });
    ok(&f.owner.call(
        &mut net,
        "community.descriptor.publish",
        None,
        admin_common::body(&next),
    ));
    let info = ok(&f.members[0].call(&mut net, "community.get", None, json!({})));
    assert_eq!(info["name"], "Renamed");
    assert_eq!(info["description"], "A place");
    assert_eq!(info["languages"], json!(["en", "ar"]));
    assert_eq!(info["categories"], json!(["gaming"]));
    assert_eq!(info["rules"], json!(["Be kind", "No spam"]));
    // Leaving lowers it.
    ok(&f.members[2].call(&mut net, "community.leave", None, json!({})));
    let info = ok(&f.members[0].call(&mut net, "community.get", None, json!({})));
    assert_eq!(info["member_count"], 3);
}
