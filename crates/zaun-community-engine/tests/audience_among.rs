//! Resolving an audience among a few candidates (how live events reach the members online)
//! gives exactly the members that resolving it whole keeps of those candidates (§9.2).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use rusqlite::{Connection, params};
use support::{Client, Net, T0, community};
use zaun_community_engine::service::{Audience, resolve_audience, resolve_audience_among};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{CommunityId, MemberId, RoleId};
use zaun_community_protocol::permissions::{Override, OverrideTarget};

fn ids(who: &Client) -> (CommunityId, MemberId) {
    (who.community.unwrap(), who.member.unwrap())
}

fn set_member(conn: &Connection, who: &Client, set: &str) {
    let (c, m) = ids(who);
    conn.execute(
        &format!("UPDATE members SET {set} WHERE community_id = ?1 AND member_id = ?2"),
        params![c.as_bytes(), m.as_bytes()],
    )
    .unwrap();
}

#[test]
fn resolving_among_candidates_equals_resolving_whole() {
    let mut net = Net::new();
    let f = community(&mut net, "Among", 7);
    let other = community(&mut net, "Elsewhere", 1);
    let c = f.owner.community.unwrap();
    let conn = Connection::open(&net.path).unwrap();
    let m = &f.members;

    // Every membership state, and a role that alone may approve members and see a channel
    // hidden from @everyone.
    set_member(
        &conn,
        &m[1],
        &format!("state = 'probation', probation_until = {}", T0 + 3_600_000),
    );
    set_member(
        &conn,
        &m[2],
        "state = 'suspended', state_before_suspension = 'active'",
    );
    set_member(
        &conn,
        &m[3],
        &format!("state = 'left', exit_reason = 'left', left_at = {T0}"),
    );
    set_member(
        &conn,
        &m[4],
        &format!("state = 'pending', joined_at = NULL, requested_at = {T0}"),
    );
    let role = RoleId::random().unwrap();
    conn.execute(
        "INSERT INTO roles (community_id, role_id, name, permissions, position, created_at) \
         VALUES (?1, ?2, 'staff', ?3, 1, 0)",
        params![c.as_bytes(), role.as_bytes(), P::APPROVE_MEMBERS.to_i64()],
    )
    .unwrap();
    for who in [&m[0], &m[3]] {
        let (_, id) = ids(who);
        conn.execute(
            "INSERT INTO member_roles (community_id, member_id, role_id) VALUES (?1, ?2, ?3)",
            params![c.as_bytes(), id.as_bytes(), role.as_bytes()],
        )
        .unwrap();
    }
    let general = f.general;
    for (target, allow, deny) in [
        (
            OverrideTarget::Role(RoleId::EVERYONE),
            P::empty(),
            P::VIEW_CHANNEL,
        ),
        (OverrideTarget::Role(role), P::VIEW_CHANNEL, P::empty()),
    ] {
        zaun_community_engine::repo::overrides::upsert(
            &conn,
            c,
            general,
            &Override {
                target,
                allow,
                deny,
            },
        )
        .unwrap();
    }

    let owner = f.owner.member.unwrap();
    let mut everyone: Vec<MemberId> = m.iter().map(|x| ids(x).1).collect();
    everyone.push(owner);
    let stranger = other.members[0].member.unwrap();
    let unknown = MemberId::random().unwrap();
    let mut candidate_sets = vec![
        Vec::new(),
        everyone.clone(),
        vec![ids(&m[0]).1, ids(&m[2]).1, ids(&m[4]).1],
        vec![ids(&m[1]).1, ids(&m[3]).1, owner, stranger, unknown],
    ];
    for set in &mut candidate_sets {
        set.sort_unstable();
    }
    let audiences = [
        Audience::Bound,
        Audience::Admitted { except: None },
        Audience::Admitted {
            except: Some(ids(&m[0]).1),
        },
        Audience::Members(vec![
            ids(&m[2]).1,
            owner,
            ids(&m[3]).1,
            ids(&m[2]).1,
            stranger,
            ids(&m[5]).1,
        ]),
        Audience::ChannelViewers(general),
        Audience::Permission(P::APPROVE_MEMBERS),
        Audience::Permission(P::SEND_MESSAGES),
        Audience::Watchers {
            channel: general,
            also: vec![ids(&m[2]).1, stranger, unknown, ids(&m[5]).1, owner],
            except: vec![ids(&m[0]).1],
        },
        Audience::Watchers {
            channel: general,
            also: Vec::new(),
            except: vec![owner, ids(&m[3]).1],
        },
    ];
    let mut kept = 0;
    for audience in &audiences {
        let whole = resolve_audience(&conn, c, audience, T0).unwrap();
        for candidates in &candidate_sets {
            let expected: Vec<MemberId> = whole
                .iter()
                .copied()
                .filter(|x| candidates.contains(x))
                .collect();
            let among = resolve_audience_among(&conn, c, audience, T0, candidates).unwrap();
            assert_eq!(among, expected, "{audience:?} among {candidates:?}");
            kept += among.len();
        }
    }
    assert!(kept > 0);
}
