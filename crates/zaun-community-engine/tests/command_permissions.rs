//! Per-command permissions (specification §8.14 "Command permissions"): `command.permissions.*`,
//! the check at `interaction.create`, filtered `command.list`, export and audit.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::ix_support;
use crate::support;

use ix_support::{World, err};
use serde_json::{Value, json};
use support::ok;
use zaun_community_protocol::ids::{ChannelId, RoleId};

const OWNER: usize = 2;
const PERSON: usize = 1;
const EVERYONE: &str = "AAAAAAAAAAAAAAAAAAAAAA";

fn commands() -> Value {
    json!([
        {"name": "ping", "description": "Ping"},
        {"name": "ban", "description": "Ban", "default_member_permissions": "256"},
        {"type": 2, "name": "Profile"}
    ])
}

struct Setup {
    w: World,
    ping: Value,
    ban: Value,
    profile: Value,
}

fn setup() -> Setup {
    let mut w = World::new();
    let cmds = w.set_commands(commands());
    let by = |n: &str| cmds.iter().find(|c| c["name"] == n).unwrap()["command_id"].clone();
    let (ping, ban, profile) = (by("ping"), by("ban"), by("Profile"));
    w.pull();
    Setup {
        w,
        ping,
        ban,
        profile,
    }
}

impl Setup {
    fn set(&mut self, who: usize, command: &Value, overrides: Value) -> Value {
        let body = json!({"bot_id": self.w.bot_id, "command_id": command, "overrides": overrides});
        let resp = self.w.call(who, "command.permissions.update", body);
        self.w.pull();
        resp
    }

    fn try_ping(&mut self, who: usize) -> Value {
        let body = json!({"type": 2, "data": {"command_id": self.ping}});
        let resp = self.w.call(who, "interaction.create", body);
        self.w.pull();
        resp
    }

    /// Names in `command.list` for `who`, in `channel` (none: the list without a channel).
    fn listed(&mut self, who: usize, channel: Option<ChannelId>) -> Vec<String> {
        let client = match who {
            OWNER => &mut self.w.fx.owner,
            n => &mut self.w.fx.members[n],
        };
        let resp = client.call(&mut self.w.net, "command.list", channel, json!({}));
        ok(&resp)["commands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// A new role with `permissions`, held by the person.
    fn role_for_person(&mut self, permissions: &str) -> RoleId {
        let role = ok(&self.w.call(
            OWNER,
            "role.create",
            json!({"name": "r", "permissions": permissions}),
        ));
        let id = RoleId::from_b64(role["role_id"].as_str().unwrap()).unwrap();
        let person = self.w.fx.members[PERSON].member.unwrap();
        ok(&self.w.call(
            OWNER,
            "member.roles.update",
            json!({"member_id": person, "add": [id], "remove": []}),
        ));
        self.w.pull();
        id
    }

    fn new_channel(&mut self) -> ChannelId {
        let ch = ok(&self.w.call(
            OWNER,
            "channel.create",
            json!({"kind": {"t": "text"}, "name": "bots"}),
        ));
        self.w.pull();
        ChannelId::from_b64(ch["channel_id"].as_str().unwrap()).unwrap()
    }
}

#[test]
fn a_denied_member_is_refused_and_the_bot_hears_nothing() {
    let mut s = setup();
    let person = s.w.fx.members[PERSON].member.unwrap();
    let ping = s.ping.clone();
    ok(&s.set(
        OWNER,
        &ping,
        json!([{"kind": "member", "id": person, "allow": false}]),
    ));
    let before = s.w.bot().events_of("interaction.created").len();
    let refused = s.try_ping(PERSON);
    assert_eq!(err(&refused), "FORBIDDEN");
    // The refusal names no missing bits: the overrides refused it, not a permission.
    assert!(refused["error"].get("missing").is_none(), "{refused}");
    assert_eq!(s.w.bot().events_of("interaction.created").len(), before);
    // The owner bypasses overrides.
    ok(&s.try_ping(OWNER));
}

#[test]
fn roles_everyone_and_the_member_take_precedence_in_turn() {
    let mut s = setup();
    let ping = s.ping.clone();
    // @everyone denied: the person cannot.
    ok(&s.set(
        OWNER,
        &ping,
        json!([{"kind": "role", "id": EVERYONE, "allow": false}]),
    ));
    assert_eq!(err(&s.try_ping(PERSON)), "FORBIDDEN");
    // A role of theirs allowed beats @everyone.
    let helpers = s.role_for_person("0");
    let person = s.w.fx.members[PERSON].member.unwrap();
    ok(&s.set(
        OWNER,
        &ping,
        json!([
            {"kind": "role", "id": EVERYONE, "allow": false},
            {"kind": "role", "id": helpers, "allow": true}
        ]),
    ));
    ok(&s.try_ping(PERSON));
    // Another role of theirs denied: deny wins at the same level.
    let muted = s.role_for_person("0");
    ok(&s.set(
        OWNER,
        &ping,
        json!([
            {"kind": "role", "id": helpers, "allow": true},
            {"kind": "role", "id": muted, "allow": false}
        ]),
    ));
    assert_eq!(err(&s.try_ping(PERSON)), "FORBIDDEN");
    // The member's own override beats its roles.
    ok(&s.set(
        OWNER,
        &ping,
        json!([
            {"kind": "role", "id": muted, "allow": false},
            {"kind": "member", "id": person, "allow": true}
        ]),
    ));
    ok(&s.try_ping(PERSON));
}

#[test]
fn channels_bot_wide_defaults_and_the_commands_own_list() {
    let mut s = setup();
    let general = s.w.general();
    let bots = s.new_channel();
    // Bot-wide: only in #bots.
    ok(&s.set(
        OWNER,
        &Value::Null,
        json!([
            {"kind": "channel", "id": ChannelId::ALL, "allow": false},
            {"kind": "channel", "id": bots, "allow": true}
        ]),
    ));
    assert_eq!(err(&s.try_ping(PERSON)), "FORBIDDEN");
    assert_eq!(s.listed(PERSON, Some(general)), Vec::<String>::new());
    let mut in_bots = s.listed(PERSON, Some(bots));
    in_bots.sort();
    // `ban` needs BAN_MEMBERS (`default_member_permissions`), which the person lacks.
    assert_eq!(in_bots, ["Profile", "ping"]);
    // Without a channel: what some channel allows.
    assert_eq!(s.listed(PERSON, None).len(), 2);
    // `ping` gets a list of its own: the bot-wide one no longer applies to it.
    let ping = s.ping.clone();
    ok(&s.set(
        OWNER,
        &ping,
        json!([{"kind": "channel", "id": bots, "allow": false}]),
    ));
    ok(&s.try_ping(PERSON));
    assert_eq!(s.listed(PERSON, Some(general)), ["ping"]);
    assert_eq!(s.listed(PERSON, Some(bots)), ["Profile"]);
    // A manager (the owner) sees everything everywhere.
    assert_eq!(s.listed(OWNER, Some(general)).len(), 3);
}

#[test]
fn overrides_never_lift_default_member_permissions() {
    let mut s = setup();
    let person = s.w.fx.members[PERSON].member.unwrap();
    let ban = s.ban.clone();
    ok(&s.set(
        OWNER,
        &ban,
        json!([{"kind": "member", "id": person, "allow": true}]),
    ));
    let body = json!({"type": 2, "data": {"command_id": ban}});
    let refused = s.w.call(PERSON, "interaction.create", body);
    assert_eq!(err(&refused), "FORBIDDEN");
    assert_eq!(refused["error"]["missing"], json!("256"));
}

#[test]
fn community_managers_bypass_overrides() {
    let mut s = setup();
    let ping = s.ping.clone();
    ok(&s.set(
        OWNER,
        &ping,
        json!([{"kind": "role", "id": EVERYONE, "allow": false}]),
    ));
    assert_eq!(err(&s.try_ping(PERSON)), "FORBIDDEN");
    // MANAGE_COMMUNITY (bit 3).
    s.role_for_person("8");
    ok(&s.try_ping(PERSON));
    assert!(
        s.listed(PERSON, Some(s.w.general()))
            .contains(&"ping".to_owned())
    );
}

#[test]
fn updating_needs_manage_community_and_manage_roles_for_roles_and_is_audited() {
    let mut s = setup();
    let ping = s.ping.clone();
    let person = s.w.fx.members[PERSON].member.unwrap();
    let get = json!({"bot_id": s.w.bot_id});
    assert_eq!(
        err(&s.w.call(PERSON, "command.permissions.get", get.clone())),
        "FORBIDDEN"
    );
    assert_eq!(
        err(&s.set(
            PERSON,
            &ping,
            json!([{"kind": "member", "id": person, "allow": true}])
        )),
        "FORBIDDEN"
    );
    // MANAGE_COMMUNITY alone: member and channel overrides, not role ones.
    s.role_for_person("8");
    ok(&s.set(
        PERSON,
        &ping,
        json!([{"kind": "member", "id": person, "allow": true}]),
    ));
    assert_eq!(
        err(&s.set(
            PERSON,
            &ping,
            json!([{"kind": "role", "id": EVERYONE, "allow": false}])
        )),
        "FORBIDDEN"
    );
    // ... and with MANAGE_ROLES (bit 2) too.
    s.role_for_person("4");
    ok(&s.set(
        PERSON,
        &ping,
        json!([{"kind": "role", "id": EVERYONE, "allow": false}]),
    ));
    // Every target must exist.
    let unknown = RoleId::random().unwrap();
    let bad = s.set(
        OWNER,
        &ping,
        json!([{"kind": "role", "id": unknown, "allow": true}]),
    );
    assert_eq!(err(&bad), "BAD_REQUEST");
    assert_eq!(bad["error"]["field"], "overrides.id");
    // Another bot's command, or none at all.
    let ghost = json!(zaun_community_protocol::ids::CommandId::random().unwrap());
    assert_eq!(err(&s.set(OWNER, &ghost, json!([]))), "NOT_FOUND");
    let listed = ok(&s.w.call(OWNER, "command.permissions.get", get));
    assert_eq!(listed["permissions"].as_array().unwrap().len(), 1);
    assert_eq!(listed["permissions"][0]["command_id"], ping);
    assert_eq!(listed["permissions"][0]["overrides"][0]["kind"], "role");
    // Managers hear of it; others do not.
    let event = s.w.last(OWNER, "command.permissions_updated").unwrap();
    assert_eq!(event["body"]["overrides"][0]["id"], EVERYONE);
    let bot_member = s.w.fx.members[0].member.unwrap();
    let audit = ok(&s.w.call(
        OWNER,
        "audit.list",
        json!({"limit": 10, "action": "command.permissions_update"}),
    ));
    let entries = audit["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["target"]["c"], json!(bot_member));
    let change = entries[0]["changes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["field"] == "overrides")
        .unwrap();
    assert_eq!(change["new"][0]["kind"], "role");
}

#[test]
fn members_without_management_do_not_hear_of_updates_but_relist() {
    let mut s = setup();
    let ping = s.ping.clone();
    let before = s.w.fx.members[PERSON].events_of("command.updated").len();
    ok(&s.set(
        OWNER,
        &ping,
        json!([{"kind": "role", "id": EVERYONE, "allow": false}]),
    ));
    assert!(s.w.last(PERSON, "command.permissions_updated").is_none());
    // `command.updated` tells their client to list its commands again.
    assert_eq!(
        s.w.fx.members[PERSON].events_of("command.updated").len(),
        before + 1
    );
    // An unchanged list says nothing.
    ok(&s.set(
        OWNER,
        &ping,
        json!([{"kind": "role", "id": EVERYONE, "allow": false}]),
    ));
    assert_eq!(
        s.w.fx.members[PERSON].events_of("command.updated").len(),
        before + 1
    );
}

#[test]
fn overrides_follow_command_ids_through_command_set() {
    let mut s = setup();
    let (ping, profile) = (s.ping.clone(), s.profile.clone());
    let deny = json!([{"kind": "role", "id": EVERYONE, "allow": false}]);
    ok(&s.set(OWNER, &ping, deny.clone()));
    ok(&s.set(OWNER, &profile, deny));
    // The bot sets its commands again (as on every start), without `Profile`.
    s.w.set_commands(json!([{"name": "ping", "description": "Ping"}]));
    assert_eq!(err(&s.try_ping(PERSON)), "FORBIDDEN");
    let listed = ok(&s.w.call(
        OWNER,
        "command.permissions.get",
        json!({"bot_id": s.w.bot_id}),
    ));
    let lists = listed["permissions"].as_array().unwrap();
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0]["command_id"], ping);
}

#[test]
fn overrides_travel_in_exports_and_go_with_the_bot() {
    let mut s = setup();
    let ping = s.ping.clone();
    ok(&s.set(
        OWNER,
        &ping,
        json!([{"kind": "role", "id": EVERYONE, "allow": false}]),
    ));
    assert!(
        zaun_community_engine::export::TABLES
            .iter()
            .any(|(t, _)| *t == "command_permissions")
    );
    let db = rusqlite::Connection::open(&s.w.net.path).unwrap();
    let count = |db: &rusqlite::Connection| -> i64 {
        db.query_row("SELECT count(*) FROM command_permissions", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(count(&db), 1);
    ok(&s.w.call(OWNER, "bot.remove", json!({"bot_id": s.w.bot_id})));
    assert_eq!(count(&db), 0);
}
