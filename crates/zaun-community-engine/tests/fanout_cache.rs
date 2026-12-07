//! The distributor's batched reads and shared resolutions against per-member resolution
//! (specification §10.5, permissions §3): for random communities (roles, role and member
//! overrides on a channel, a category and its synced child, locked channels, timeouts,
//! membership states, probation, waiting periods, invitation overrides, lockdowns, floors),
//! who gets a post is exactly who `Actor::load` + `channel_permissions` + `floor_of` says,
//! one post per drain and two channels in one drain, and every shared result equals the
//! member's own.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::cell::RefCell;

use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use rusqlite::{Connection, params};
use serde_json::json;
use support::{Client, Fixture, Net, community, ok};
use zaun_community_engine::repo::{counters, overrides};
use zaun_community_engine::service::{
    Actor, ChannelView, CommunityScope, SharedResolutions, floor_of,
};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, RoleId};
use zaun_community_protocol::permissions::{Override, OverrideTarget};

const MIN: u64 = 60_000;
const MEMBERS: usize = 9;

/// A drawn community state; small domains, so members often share inputs.
#[derive(Debug, Clone)]
struct World {
    everyone: P,
    roles: [P; 3],
    members: Vec<Who>,
    /// (channel 0..3, target: 0 `@everyone`, 1..=3 a role, 4.. a member; allow; deny).
    overrides: Vec<(usize, usize, P, P)>,
    locked: [bool; 2],
    policy: (bool, bool),
    /// (expiry: past, now + 1, in an hour; restrict newcomers; permission mask).
    lockdown: Option<(u8, bool, P)>,
}

#[derive(Debug, Clone)]
struct Who {
    held: u8,
    state: &'static str,
    timeout: u8,
    joined: u8,
    invite: (bool, bool),
    floor: u8,
}

fn bits() -> impl Strategy<Value = P> {
    let pool = vec![
        P::VIEW_CHANNEL,
        P::READ_MESSAGE_HISTORY,
        P::SEND_MESSAGES,
        P::ATTACH_FILES,
        P::MANAGE_CHANNELS,
        P::ADMINISTRATOR,
    ];
    prop::sample::subsequence(pool, 0..=3)
        .prop_map(|v| v.into_iter().fold(P::empty(), |a, b| a | b))
}

fn who() -> impl Strategy<Value = Who> {
    let state = prop::sample::select(vec![
        "active",
        "active",
        "probation",
        "suspended",
        "pending",
        "left",
    ]);
    (0u8..8, state, 0u8..5, 0u8..4, any::<(bool, bool)>(), 0u8..4).prop_map(
        |(held, state, timeout, joined, invite, floor)| Who {
            held,
            state,
            timeout,
            joined,
            invite,
            floor,
        },
    )
}

prop_compose! {
    fn world()(
        everyone in bits(),
        roles in [bits(), bits(), bits()],
        members in prop::collection::vec(who(), MEMBERS),
        overrides in prop::collection::vec((0usize..3, 0usize..4 + MEMBERS, bits(), bits()), 0..6),
        locked in any::<[bool; 2]>(),
        policy in any::<(bool, bool)>(),
        lockdown in proptest::option::of((0u8..3, any::<bool>(), bits())),
    ) -> World {
        // Viewing is the common case: `@everyone` views unless an override says otherwise.
        World { everyone: everyone | P::VIEW_CHANNEL | P::READ_MESSAGE_HISTORY, roles, members, overrides, locked, policy, lockdown }
    }
}

struct Place {
    net: Net,
    f: Fixture,
    c: CommunityId,
    /// general, category, child (synced with the category).
    channels: [ChannelId; 3],
    computed: usize,
    asked: usize,
}

fn db(net: &Net) -> Connection {
    Connection::open(&net.path).unwrap()
}

fn int(v: u64) -> i64 {
    i64::try_from(v).unwrap()
}

fn mid(who: &Client) -> MemberId {
    who.member.unwrap()
}

fn created_in(who: &Client, ch: ChannelId) -> usize {
    let ch = json!(ch);
    who.events_of("message.created")
        .iter()
        .filter(|e| e["channel_id"] == ch)
        .count()
}

impl Place {
    fn new() -> Self {
        let mut net = Net::new();
        let mut f = community(&mut net, "Cache", MEMBERS);
        let c = f.genesis.community_id;
        let mut create = |body| {
            let r = ok(&f.owner.call(&mut net, "channel.create", None, body));
            serde_json::from_value(r["channel_id"].clone()).unwrap()
        };
        let cat: ChannelId = create(json!({ "kind": { "t": "category" }, "name": "cat" }));
        let child = create(json!({ "kind": { "t": "text" }, "name": "child", "parent_id": cat }));
        let general = f.general;
        let mut place = Self {
            net,
            f,
            c,
            channels: [general, cat, child],
            computed: 0,
            asked: 0,
        };
        pull_all(&mut place);
        place
    }

    /// Every member active again, and every client caught up: a member that was not one
    /// could not acknowledge, and its connection would stall (§10.5).
    fn restore(&mut self) {
        db(&self.net)
            .execute(
                "UPDATE members SET state = 'active', state_before_suspension = NULL, \
                 exit_reason = NULL, left_at = NULL, probation_until = NULL, \
                 suspended_until = NULL, joined_at = coalesce(joined_at, requested_at) \
                 WHERE community_id = ?1 AND member_id != ?2",
                params![self.c.as_bytes(), mid(&self.f.owner).as_bytes()],
            )
            .unwrap();
        pull_all(self);
    }

    /// Writes `w` over the community as of `now`.
    fn apply(&self, w: &World, now: u64) {
        let conn = db(&self.net);
        let c = self.c.as_bytes();
        for sql in [
            "DELETE FROM permission_overwrites WHERE community_id = ?1",
            "DELETE FROM member_roles WHERE community_id = ?1",
            "DELETE FROM roles WHERE community_id = ?1 AND position > 0",
            "DELETE FROM lockdowns WHERE community_id = ?1",
        ] {
            conn.execute(sql, params![c]).unwrap();
        }
        conn.execute(
            "UPDATE roles SET permissions = ?2 WHERE community_id = ?1",
            params![c, w.everyone.to_i64()],
        )
        .unwrap();
        let roles: Vec<RoleId> = (1..=3).map(|_| RoleId::random().unwrap()).collect();
        for (i, (role, perms)) in roles.iter().zip(w.roles).enumerate() {
            conn.execute(
                "INSERT INTO roles (community_id, role_id, name, permissions, position, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, 0)",
                params![c, role.as_bytes(), format!("r{i}"), perms.to_i64(), int(i as u64 + 1)],
            )
            .unwrap();
        }
        let (general, child) = (self.channels[0], self.channels[2]);
        for (ch, locked) in [(general, w.locked[0]), (child, w.locked[1])] {
            conn.execute(
                "UPDATE channels SET locked = ?3 WHERE community_id = ?1 AND channel_id = ?2",
                params![c, ch.as_bytes(), locked],
            )
            .unwrap();
        }
        conn.execute(
            "UPDATE admission_policy SET waiting_period_s = ?2, newcomer_restrictions = ?3 WHERE community_id = ?1",
            params![c, if w.policy.0 { 60 } else { 0 }, if w.policy.1 { P::SEND_MESSAGES.to_i64() } else { 0 }],
        )
        .unwrap();
        for (m, who) in self.f.members.iter().zip(&w.members) {
            let id = mid(m);
            for (i, role) in roles.iter().enumerate() {
                if who.held & (1 << i) != 0 {
                    conn.execute(
                        "INSERT INTO member_roles (community_id, member_id, role_id) VALUES (?1, ?2, ?3)",
                        params![c, id.as_bytes(), role.as_bytes()],
                    )
                    .unwrap();
                }
            }
            let joined =
                [now - 120 * MIN, now - 100_000, now - 10_000, now][usize::from(who.joined)];
            let timeout = [
                None,
                Some(now - 1),
                Some(now),
                Some(now + 1),
                Some(now + 10 * MIN),
            ][usize::from(who.timeout)];
            let state = match who.state {
                "probation" => format!(
                    "state = 'probation', joined_at = {}, probation_until = {}",
                    int(joined),
                    int(now + 60 * MIN)
                ),
                "suspended" => format!(
                    "state = 'suspended', state_before_suspension = 'active', joined_at = {}",
                    int(joined)
                ),
                "pending" => "state = 'pending', joined_at = NULL".to_owned(),
                "left" => format!(
                    "state = 'left', exit_reason = 'left', left_at = {}, joined_at = {}",
                    int(now),
                    int(joined)
                ),
                _ => format!("state = 'active', joined_at = {}", int(joined)),
            };
            // One statement, so the row's `CHECK`s hold; the later assignment of a column wins.
            let reset = "state_before_suspension = NULL, exit_reason = NULL, left_at = NULL, probation_until = NULL, suspended_until = NULL";
            conn.execute(
                &format!(
                    "UPDATE members SET {reset}, {state}, timeout_until = ?3, admission_newcomer = ?4, admission_waiting_s = ?5 \
                     WHERE community_id = ?1 AND member_id = ?2"
                ),
                params![
                    c,
                    id.as_bytes(),
                    timeout.map(int),
                    who.invite.0.then(|| P::ATTACH_FILES.to_i64()),
                    who.invite.1.then_some(120i64)
                ],
            )
            .unwrap();
            for ch in [general, child] {
                let head = counters::channel(&conn, self.c, ch).unwrap().head;
                match who.floor {
                    1 => {
                        conn.execute(
                            "DELETE FROM member_channel_floor WHERE community_id = ?1 AND member_id = ?2 AND channel_id = ?3",
                            params![c, id.as_bytes(), ch.as_bytes()],
                        )
                        .unwrap();
                    }
                    2 => {
                        conn.execute(
                            "INSERT INTO member_channel_floor (community_id, member_id, channel_id, floor_seq, set_at, access_seq) \
                             VALUES (?1, ?2, ?3, ?4, 0, 0) ON CONFLICT DO UPDATE SET floor_seq = excluded.floor_seq",
                            params![c, id.as_bytes(), ch.as_bytes(), int(head + 5)],
                        )
                        .unwrap();
                    }
                    _ => {
                        conn.execute(
                            "INSERT INTO member_channel_floor (community_id, member_id, channel_id, floor_seq, set_at, access_seq) \
                             VALUES (?1, ?2, ?3, 1, 0, 0) ON CONFLICT DO UPDATE SET floor_seq = 1",
                            params![c, id.as_bytes(), ch.as_bytes()],
                        )
                        .unwrap();
                    }
                }
            }
        }
        for &(ch, target, allow, deny) in &w.overrides {
            let target = match target {
                0 => OverrideTarget::Role(RoleId::EVERYONE),
                1..=3 => OverrideTarget::Role(roles[target - 1]),
                n => OverrideTarget::Member(mid(&self.f.members[n - 4])),
            };
            let o = Override {
                target,
                allow: allow & P::CHANNEL_SCOPED,
                deny: (deny & P::CHANNEL_SCOPED) - allow,
            };
            if !(o.allow | o.deny).is_empty() {
                overrides::upsert(&conn, self.c, self.channels[ch], &o).unwrap();
            }
        }
        if let Some((expiry, newcomers, mask)) = w.lockdown {
            let expires = [now - 1, now + 1, now + 60 * MIN][usize::from(expiry)];
            conn.execute(
                "INSERT INTO lockdowns (community_id, lockdown_id, permission_mask, pause_joins, \
                 disable_redemption, force_approval, restrict_newcomers_s, disable_links, \
                 min_slowmode_s, restrict_expensive, actor_member_id, created_at, expires_at) \
                 VALUES (?1, ?2, ?3, 0, 0, 0, ?4, 0, 0, 0, ?5, ?6, ?7)",
                params![
                    c,
                    [7u8; 16],
                    mask.to_i64(),
                    if newcomers { 60 } else { 0 },
                    mid(&self.f.owner).as_bytes(),
                    int(now - MIN),
                    int(expires)
                ],
            )
            .unwrap();
        }
    }

    /// Who should get the newest post in `ch`, per member, resolved one by one; and the
    /// shared resolutions over the batched actors checked against each member's own.
    fn expected(&mut self, ch: ChannelId, now: u64) -> Vec<bool> {
        let conn = db(&self.net);
        let ids: Vec<MemberId> = std::iter::once(&self.f.owner)
            .chain(&self.f.members)
            .map(mid)
            .collect();
        let seq = counters::channel(&conn, self.c, ch).unwrap().head;
        let batched = CommunityScope::load(&conn, self.c, now)
            .unwrap()
            .actors(&conn, &ids)
            .unwrap();
        for v in self.channels {
            let mut shared =
                SharedResolutions::new(ChannelView::load(&conn, self.c, v).unwrap().unwrap(), now);
            for m in &ids {
                let one = Actor::load(&conn, self.c, *m, now).unwrap();
                assert_eq!(one.as_ref(), batched.get(m), "batched actor");
                let Some(one) = one else { continue };
                let own = one.resolver(now).channel(&shared.view().input());
                assert_eq!(shared.of(&batched[m]), own, "shared resolution");
                self.asked += 1;
            }
            self.computed += shared.computed();
        }
        let view = ChannelView::load(&conn, self.c, ch).unwrap().unwrap();
        ids.iter()
            .map(|m| {
                let Some(a) = Actor::load(&conn, self.c, *m, now).unwrap() else {
                    return false;
                };
                a.state().is_admitted()
                    && a.resolver(now).channel(&view.input()).has(P::VIEW_CHANNEL)
                    && seq > floor_of(&conn, &a, ch).unwrap()
            })
            .collect()
    }
}

#[test]
fn cached_fan_out_equals_per_member_resolution() {
    let place = RefCell::new(Place::new());
    let mut runner = TestRunner::new(Config {
        cases: 128,
        failure_persistence: None,
        ..Config::default()
    });
    runner
        .run(&world(), |w| {
            let mut p = place.borrow_mut();
            p.net.advance(20_000);
            let now = p.net.clock_now();
            p.apply(&w, now);
            let (general, child) = (p.channels[0], p.channels[2]);
            let mut wanted = Vec::new();
            for ch in [general, child] {
                let before = counts(&p, ch);
                let Place { net, f, .. } = &mut *p;
                ok(&f.owner.call(net, "message.send", Some(ch), json!({ "content": "hi" })));
                pull_all(&mut p);
                let expect = p.expected(ch, now);
                prop_assert_eq!(delta(&p, ch, &before), expect.clone(), "post in {:?}", ch);
                wanted.push(expect);
            }
            // Both posts again, in one drain batch.
            let before: Vec<Vec<usize>> = [general, child].iter().map(|ch| counts(&p, *ch)).collect();
            let conn = db(&p.net);
            let n = conn
                .execute(
                    "UPDATE outbox SET state = 'pending', done_at = NULL WHERE event_id IN \
                     (SELECT max(event_id) FROM events WHERE channel_id IN (?1, ?2) GROUP BY channel_id)",
                    params![general.as_bytes(), child.as_bytes()],
                )
                .unwrap();
            prop_assert_eq!(n, 2);
            p.net.tick();
            pull_all(&mut p);
            for (i, ch) in [general, child].into_iter().enumerate() {
                prop_assert_eq!(delta(&p, ch, &before[i]), wanted[i].clone(), "one batch, {:?}", ch);
            }
            prop_assert!(p.net.engine.take_diagnostics().is_empty());
            p.restore();
            Ok(())
        })
        .unwrap();
    // Not vacuous: members really shared results (about one in seven with these domains).
    let p = place.borrow();
    assert!(
        p.computed + p.asked / 20 < p.asked,
        "members shared: {} computed of {}",
        p.computed,
        p.asked
    );
}

fn counts(p: &Place, ch: ChannelId) -> Vec<usize> {
    std::iter::once(&p.f.owner)
        .chain(&p.f.members)
        .map(|x| created_in(x, ch))
        .collect()
}

fn delta(p: &Place, ch: ChannelId, before: &[usize]) -> Vec<bool> {
    std::iter::once(&p.f.owner)
        .chain(&p.f.members)
        .zip(before)
        .map(|(x, b)| {
            let n = created_in(x, ch) - b;
            assert!(n <= 1, "at most once");
            n == 1
        })
        .collect()
}

/// Pulls every client and acknowledges what it got, so no window fills or stalls.
fn pull_all(p: &mut Place) {
    let Place { net, f, .. } = p;
    for x in std::iter::once(&mut f.owner).chain(f.members.iter_mut()) {
        x.pull(net);
        x.ack(net);
    }
}

/// A member named again, even across the 64-id chunks of one read, is loaded once: the same
/// `Actor`, roles not doubled.
#[test]
fn repeated_ids_load_each_member_once() {
    let mut net = Net::new();
    let f = community(&mut net, "Twice", 2);
    let c = f.genesis.community_id;
    let conn = db(&net);
    let (a, b) = (mid(&f.members[0]), mid(&f.members[1]));
    let role = RoleId::random().unwrap();
    conn.execute(
        "INSERT INTO roles (community_id, role_id, name, permissions, position, created_at) \
         VALUES (?1, ?2, 'r', ?3, 1, 0)",
        params![c.as_bytes(), role.as_bytes(), P::MANAGE_CHANNELS.to_i64()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO member_roles (community_id, member_id, role_id) VALUES (?1, ?2, ?3)",
        params![c.as_bytes(), a.as_bytes(), role.as_bytes()],
    )
    .unwrap();
    let now = net.clock_now();
    let mut ids = vec![a; 70];
    ids.push(b);
    ids.push(a);
    let actors = CommunityScope::load(&conn, c, now)
        .unwrap()
        .actors(&conn, &ids)
        .unwrap();
    assert_eq!(actors.len(), 2);
    for m in [a, b] {
        assert_eq!(
            Some(&actors[&m]),
            Actor::load(&conn, c, m, now).unwrap().as_ref()
        );
    }
    assert_eq!(actors[&a].roles.len(), 1);
}
