//! The community-wide inputs of an [`Actor`] at one instant, read once, and the members of a
//! community built on them: one at a time, or a whole recipient set with one statement per
//! chunk of members (the distributor).

use std::collections::HashMap;

use rusqlite::Connection;
use zaun_community_protocol::ids::RoleId;
use zaun_community_protocol::permissions::{Lockdown, Role};

use crate::prelude::*;
use crate::repo::members::{MemberRecord, roles as member_roles};
use crate::repo::{admission, audit, communities, members, roles};

/// The community-wide inputs of an [`Actor`] at one instant: the owner, every role (with
/// `@everyone`), the admission policy and the active lockdown. [`CommunityScope::actor`]
/// then reads only the member row and its role ids, and gives the same `Actor` as
/// [`Actor::load`] would at the same `now` on the same database state; so a scope must not
/// outlive a write to those tables (the distributor keeps one per drain batch).
#[derive(Debug, Clone)]
pub struct CommunityScope {
    community: CommunityId,
    owner: Option<MemberId>,
    roles: HashMap<RoleId, Role>,
    everyone: Permissions,
    newcomer: Permissions,
    waiting_ms: u64,
    lockdown: Option<(Lockdown, u32)>,
}

impl CommunityScope {
    /// Reads the community-wide part of `c` at `now`.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn load(conn: &Connection, c: CommunityId, now: u64) -> rusqlite::Result<Self> {
        let mut roles = HashMap::new();
        for r in roles::list(conn, c)? {
            roles.insert(
                r.role_id,
                Role {
                    id: r.role_id,
                    permissions: r.permissions,
                    position: u32::try_from(r.position).unwrap_or(0),
                },
            );
        }
        let everyone = roles
            .get(&RoleId::EVERYONE)
            .map_or(Permissions::empty(), |r| r.permissions);
        let policy = admission::get(conn, c)?;
        Ok(Self {
            community: c,
            owner: communities::owner(conn, c)?,
            roles,
            everyone,
            newcomer: policy
                .as_ref()
                .map_or(Permissions::empty(), |p| p.newcomer_restrictions),
            waiting_ms: policy.map_or(0, |p| p.waiting_period_s.saturating_mul(1000)),
            lockdown: audit::active_lockdown(conn, c, now)?,
        })
    }

    /// The community.
    #[must_use]
    pub const fn community(&self) -> CommunityId {
        self.community
    }

    /// Member `m` with this scope; `None` when no such member exists.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn actor(&self, conn: &Connection, m: MemberId) -> rusqlite::Result<Option<Actor>> {
        let Some(member) = members::get(conn, self.community, m)? else {
            return Ok(None);
        };
        let held = member_roles::list(conn, self.community, m)?;
        Ok(Some(self.build(member, &held)))
    }

    /// Every member of `ids` that exists, by id, each the same `Actor` as
    /// [`CommunityScope::actor`] gives: the member rows and role assignments are read for
    /// all of them at once. Repeated ids count once.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn actors(
        &self,
        conn: &Connection,
        ids: &[MemberId],
    ) -> rusqlite::Result<HashMap<MemberId, Actor>> {
        // Once each: a member repeated in two chunks would get its roles twice.
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        let ids = ids.as_slice();
        let mut held: HashMap<MemberId, Vec<RoleId>> = HashMap::new();
        for (m, role) in member_roles::list_many(conn, self.community, ids)? {
            held.entry(m).or_default().push(role);
        }
        let mut out = HashMap::with_capacity(ids.len());
        for member in members::get_many(conn, self.community, ids)? {
            let roles = held.get(&member.member_id).map_or(&[][..], Vec::as_slice);
            out.insert(member.member_id, self.build(member, roles));
        }
        Ok(out)
    }

    /// The `Actor` of `member`, holding the existing roles of `held` ordered by position (as
    /// `member_roles::list` reads them; positions are unique).
    fn build(&self, member: MemberRecord, held: &[RoleId]) -> Actor {
        let mut roles: Vec<Role> = held
            .iter()
            .filter_map(|id| self.roles.get(id).copied())
            .collect();
        roles.sort_by_key(|r| r.position);
        Actor {
            community: self.community,
            is_owner: self.owner == Some(member.member_id),
            newcomer: member.admission.newcomer(self.newcomer),
            waiting_ms: member.admission.waiting_ms(self.waiting_ms),
            member,
            roles,
            everyone: self.everyone,
            forced_slowmode_s: self.lockdown.map_or(0, |(_, s)| s),
            lockdown: self.lockdown.map(|(l, _)| l),
        }
    }
}
