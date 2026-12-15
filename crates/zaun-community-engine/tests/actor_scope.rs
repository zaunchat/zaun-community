//! The distributor's per-batch permission inputs (`CommunityScope`) against `Actor::load`, and
//! a drain that mixes two communities (specification §10.4, permissions §3).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use rusqlite::{Connection, params};
use serde_json::json;
use support::{Client, Net, T0, community, ok};
use zaun_community_engine::repo::channels::{self, ChannelRecord};
use zaun_community_engine::repo::overrides;
use zaun_community_engine::service::{Actor, ChannelView, CommunityScope, floor_of, floor_or_head};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, RoleId};
use zaun_community_protocol::model::{ChannelKind, HistoryAccess};
use zaun_community_protocol::permissions::{Override, OverrideTarget};

const MIN: u64 = 60_000;

fn db(net: &Net) -> Connection {
    Connection::open(&net.path).unwrap()
}

fn ids(who: &Client) -> (CommunityId, MemberId) {
    (who.community.unwrap(), who.member.unwrap())
}

fn add_role(conn: &Connection, c: CommunityId, perms: P, position: i64) -> RoleId {
    let role = RoleId::random().unwrap();
    conn.execute(
        "INSERT INTO roles (community_id, role_id, name, permissions, position, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, 0)",
        params![
            c.as_bytes(),
            role.as_bytes(),
            format!("r{position}"),
            perms.to_i64(),
            position
        ],
    )
    .unwrap();
    role
}

fn assign(conn: &Connection, who: &Client, role: RoleId) {
    let (c, m) = ids(who);
    conn.execute(
        "INSERT INTO member_roles (community_id, member_id, role_id) VALUES (?1, ?2, ?3)",
        params![c.as_bytes(), m.as_bytes(), role.as_bytes()],
    )
    .unwrap();
}

fn set_member(conn: &Connection, who: &Client, set: &str) {
    let (c, m) = ids(who);
    conn.execute(
        &format!("UPDATE members SET {set} WHERE community_id = ?1 AND member_id = ?2"),
        params![c.as_bytes(), m.as_bytes()],
    )
    .unwrap();
}

fn int(v: u64) -> i64 {
    i64::try_from(v).unwrap()
}

fn channel(
    conn: &Connection,
    c: CommunityId,
    kind: ChannelKind,
    parent: Option<ChannelId>,
    position: u32,
) -> ChannelId {
    let id = ChannelId::random().unwrap();
    let rec = ChannelRecord {
        channel_id: id,
        kind,
        name: format!("ch{position}"),
        topic: None,
        parent_id: parent,
        position,
        sync_with_parent: parent.is_some(),
        slowmode_s: 0,
        locked: false,
        typing: zaun_community_protocol::model::TypingMode::Named,
        retention_s: None,
        retention_count: None,
        history: HistoryAccess::Full,
        history_rev: 1,
        created_at: T0,
        user_limit: None,
        encrypted: false,
        bitrate: None,
    };
    channels::insert(conn, c, &rec).unwrap();
    id
}

fn overwrite(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    target: OverrideTarget,
    allow: P,
    deny: P,
) {
    overrides::upsert(
        conn,
        c,
        ch,
        &Override {
            target,
            allow,
            deny,
        },
    )
    .unwrap();
}

/// A community with every input of resolution varied: roles at several positions (one member
/// holds two), role and member overrides on a channel and on a category with a synced child,
/// a timeout, every membership state, newcomer restrictions with a waiting period, and an
/// active lockdown with a permission mask and a forced slowmode.
#[test]
fn scope_actors_equal_actor_load() {
    let mut net = Net::new();
    let f = community(&mut net, "Scope", 7);
    let other = community(&mut net, "Other", 1);
    let c = f.owner.community.unwrap();
    let conn = db(&net);
    let m = &f.members;

    let moderator = add_role(
        &conn,
        c,
        P::MANAGE_MESSAGES | P::MANAGE_SAFETY | P::KICK_MEMBERS,
        5,
    );
    let helper = add_role(&conn, c, P::MENTION_EVERYONE | P::ATTACH_FILES, 2);
    let muted = add_role(&conn, c, P::empty(), 3);
    let unused = add_role(&conn, c, P::ADMINISTRATOR, 9);
    assign(&conn, &m[0], helper);
    assign(&conn, &m[0], moderator);
    assign(&conn, &m[1], helper);
    assign(&conn, &m[2], muted);
    conn.execute(
        "UPDATE roles SET permissions = permissions | ?2 WHERE community_id = ?1 AND position = 0",
        params![c.as_bytes(), (P::ADD_REACTIONS | P::EMBED_LINKS).to_i64()],
    )
    .unwrap();

    let general = f.general;
    overwrite(
        &conn,
        c,
        general,
        OverrideTarget::Role(muted),
        P::empty(),
        P::SEND_MESSAGES | P::ADD_REACTIONS,
    );
    overwrite(
        &conn,
        c,
        general,
        OverrideTarget::Member(ids(&m[3]).1),
        P::MANAGE_MESSAGES,
        P::empty(),
    );
    overwrite(
        &conn,
        c,
        general,
        OverrideTarget::Role(RoleId::EVERYONE),
        P::empty(),
        P::EMBED_LINKS,
    );
    let category = channel(&conn, c, ChannelKind::Category, None, 10);
    let child = channel(&conn, c, ChannelKind::Text, Some(category), 11);
    let staff = channel(&conn, c, ChannelKind::Text, None, 12);
    overwrite(
        &conn,
        c,
        category,
        OverrideTarget::Role(RoleId::EVERYONE),
        P::empty(),
        P::VIEW_CHANNEL,
    );
    overwrite(
        &conn,
        c,
        category,
        OverrideTarget::Role(helper),
        P::VIEW_CHANNEL,
        P::empty(),
    );
    overwrite(
        &conn,
        c,
        staff,
        OverrideTarget::Role(RoleId::EVERYONE),
        P::empty(),
        P::VIEW_CHANNEL,
    );
    overwrite(
        &conn,
        c,
        staff,
        OverrideTarget::Role(moderator),
        P::VIEW_CHANNEL,
        P::empty(),
    );
    overwrite(
        &conn,
        c,
        staff,
        OverrideTarget::Member(ids(&m[1]).1),
        P::empty(),
        P::VIEW_CHANNEL,
    );

    set_member(
        &conn,
        &m[1],
        &format!("timeout_until = {}", int(T0 + 10 * MIN)),
    );
    set_member(&conn, &m[2], &format!("timeout_until = {}", int(T0 - MIN)));
    set_member(
        &conn,
        &m[3],
        &format!(
            "state = 'probation', probation_until = {}",
            int(T0 + 60 * MIN)
        ),
    );
    set_member(
        &conn,
        &m[4],
        "state = 'suspended', state_before_suspension = 'active'",
    );
    set_member(
        &conn,
        &m[5],
        &format!(
            "state = 'left', exit_reason = 'left', left_at = {}",
            int(T0)
        ),
    );
    set_member(
        &conn,
        &m[6],
        &format!(
            "state = 'pending', joined_at = NULL, requested_at = {}",
            int(T0)
        ),
    );
    conn.execute(
        "UPDATE admission_policy SET waiting_period_s = 900, newcomer_restrictions = ?2 \
         WHERE community_id = ?1",
        params![
            c.as_bytes(),
            (P::EMBED_LINKS | P::ATTACH_FILES | P::ADD_REACTIONS).to_i64()
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO lockdowns (community_id, lockdown_id, permission_mask, pause_joins, \
         disable_redemption, force_approval, restrict_newcomers_s, disable_links, \
         min_slowmode_s, restrict_expensive, actor_member_id, created_at, expires_at) \
         VALUES (?1, ?2, ?3, 1, 0, 0, 600, 1, 30, 0, ?4, ?5, ?6)",
        params![
            c.as_bytes(),
            [7u8; 16],
            (P::ATTACH_FILES | P::MENTION_EVERYONE).to_i64(),
            ids(&f.owner).1.as_bytes(),
            int(T0),
            int(T0 + 30 * MIN)
        ],
    )
    .unwrap();

    let mut everyone_ids: Vec<MemberId> = std::iter::once(&f.owner)
        .chain(m.iter())
        .map(|x| ids(x).1)
        .collect();
    everyone_ids.push(MemberId::random().unwrap());
    everyone_ids.push(ids(&other.owner).1);
    everyone_ids.push(ids(&other.members[0]).1);
    let views = ChannelView::all(&conn, c).unwrap();
    assert_eq!(views.len(), 4);

    let mut lockdowns = 0;
    let mut timed_out = 0;
    for now in [
        T0,
        T0 + 5 * MIN,
        T0 + 11 * MIN,
        T0 + 16 * MIN,
        T0 + 31 * MIN,
        T0 + 61 * MIN,
    ] {
        let scope = CommunityScope::load(&conn, c, now).unwrap();
        assert_eq!(scope.community(), c);
        for &id in &everyone_ids {
            let old = Actor::load(&conn, c, id, now).unwrap();
            let new = scope.actor(&conn, id).unwrap();
            assert_eq!(old, new, "member {id:?} at {now}");
            let Some(a) = old else { continue };
            let b = new.unwrap();
            lockdowns += usize::from(a.lockdown.is_some());
            timed_out += usize::from(a.member.timeout_until.is_some_and(|t| t > now));
            assert_eq!(a.resolver(now).community(), b.resolver(now).community());
            assert_eq!(a.party(now), b.party(now));
            for v in &views {
                assert_eq!(
                    a.resolver(now).channel(&v.input()),
                    b.resolver(now).channel(&v.input())
                );
                assert_eq!(v.visible_to(&a, now), v.visible_to(&b, now));
                let head =
                    || Ok(zaun_community_engine::repo::counters::channel(&conn, c, v.id())?.head);
                assert_eq!(
                    floor_of(&conn, &a, v.id()).unwrap(),
                    floor_or_head(&conn, &b, v.id(), head).unwrap()
                );
            }
        }
    }
    // The fixture really exercises what it claims.
    assert!(lockdowns > 0 && timed_out > 0);
    let a0 = Actor::load(&conn, c, ids(&m[0]).1, T0).unwrap().unwrap();
    assert_eq!(
        a0.roles.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![helper, moderator]
    );
    assert!(a0.roles.iter().all(|r| r.id != unused));
    let a2 = Actor::load(&conn, c, ids(&m[2]).1, T0).unwrap().unwrap();
    let child = ChannelView::load(&conn, c, child).unwrap().unwrap();
    assert!(child.visible_to(&a0, T0) && !child.visible_to(&a2, T0));
    assert_eq!(a0.forced_slowmode_s, 30);
    assert!(
        Actor::load(&conn, c, ids(&f.owner).1, T0)
            .unwrap()
            .unwrap()
            .is_owner
    );
    assert!(
        CommunityScope::load(&conn, c, T0)
            .unwrap()
            .actor(&conn, ids(&other.owner).1)
            .unwrap()
            .is_none()
    );
}

fn created_in(who: &Client, ch: ChannelId) -> usize {
    who.events_of("message.created")
        .iter()
        .filter(|e| e["channel_id"] == json!(ch))
        .count()
}

/// One drain batch holding channel events of two communities: each recipient's permissions
/// come from its own community's scope.
#[test]
fn a_drain_with_two_communities_uses_each_communitys_permissions() {
    let mut net = Net::new();
    let mut a = community(&mut net, "Alpha", 2);
    let mut b = community(&mut net, "Beta", 2);
    let conn = db(&net);
    // In A, member 1 cannot view `general`; in B everyone can.
    let (ca, hidden) = ids(&a.members[1]);
    overwrite(
        &conn,
        ca,
        a.general,
        OverrideTarget::Member(hidden),
        P::empty(),
        P::VIEW_CHANNEL,
    );
    let ch_a = Some(a.general);
    let ch_b = Some(b.general);
    ok(&a
        .owner
        .call(&mut net, "message.send", ch_a, json!({ "content": "in A" })));
    ok(&b
        .owner
        .call(&mut net, "message.send", ch_b, json!({ "content": "in B" })));
    for x in a.members.iter_mut().chain(b.members.iter_mut()) {
        x.pull(&mut net);
    }
    let before: Vec<usize> = a
        .members
        .iter()
        .map(|x| created_in(x, a.general))
        .chain(b.members.iter().map(|x| created_in(x, b.general)))
        .collect();
    assert_eq!(before, vec![1, 0, 1, 1]);
    // Put both posts back in the outbox; the next drain sees them in one batch.
    let n = conn
        .execute(
            "UPDATE outbox SET state = 'pending', done_at = NULL WHERE event_id IN \
             (SELECT event_id FROM events WHERE channel_id IN (?1, ?2) \
              AND event_id IN (SELECT max(event_id) FROM events GROUP BY channel_id))",
            params![a.general.as_bytes(), b.general.as_bytes()],
        )
        .unwrap();
    assert_eq!(n, 2);
    net.tick();
    for x in a.members.iter_mut().chain(b.members.iter_mut()) {
        x.pull(&mut net);
    }
    let after: Vec<usize> = a
        .members
        .iter()
        .map(|x| created_in(x, a.general))
        .chain(b.members.iter().map(|x| created_in(x, b.general)))
        .collect();
    assert_eq!(after, vec![2, 0, 2, 2]);
    let pending: i64 = conn
        .query_row(
            "SELECT count(*) FROM outbox WHERE state = 'pending'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(pending, 0);
    assert!(net.engine.take_diagnostics().is_empty());
}
