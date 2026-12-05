//! A member as the permission engine sees it: loaded once per command and turned into a
//! [`Resolver`] on demand. Code that loads many members of one community at one instant (the
//! distributor, audience filters) reads the community-wide part once as a [`CommunityScope`]
//! and only the member's own rows per member.

use std::collections::HashMap;

use rusqlite::Connection;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{CommunityId, MemberId, RoleId};
use zaun_community_protocol::model::MembershipState;
use zaun_community_protocol::permissions::{Context, Lockdown, Party, Resolver, Role, Subject};

use crate::repo::members::MemberRecord;
use crate::repo::{admission, audit, communities, member_roles, members, roles};

/// A loaded member with everything resolution needs (permissions §3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    /// The community.
    pub community: CommunityId,
    /// The member row.
    pub member: MemberRecord,
    /// The roles it holds (without `@everyone`).
    pub roles: Vec<Role>,
    /// Whether it is the owner bound by the descriptor.
    pub is_owner: bool,
    /// `@everyone`'s permissions.
    pub everyone: Permissions,
    /// The newcomer mask in force for the member: the admission policy's, plus its
    /// invitation's (§8.6).
    pub newcomer: Permissions,
    /// The waiting period in force for the member, ms: the longer of the admission policy's
    /// and its invitation's (§8.6).
    pub waiting_ms: u64,
    /// The active lockdown, if any.
    pub lockdown: Option<Lockdown>,
    /// The active lockdown's forced minimum slowmode, seconds (0 when none).
    pub forced_slowmode_s: u32,
}

impl Actor {
    /// Loads member `m` of `c` at `now`; `None` when no such member exists.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn load(
        conn: &Connection,
        c: CommunityId,
        m: MemberId,
        now: u64,
    ) -> rusqlite::Result<Option<Self>> {
        let Some(member) = members::get(conn, c, m)? else {
            return Ok(None);
        };
        let mut held = Vec::new();
        for id in member_roles::list(conn, c, m)? {
            if let Some(r) = roles::get(conn, c, id)? {
                held.push(Role {
                    id,
                    permissions: r.permissions,
                    position: u32::try_from(r.position).unwrap_or(0),
                });
            }
        }
        let everyone =
            roles::get(conn, c, RoleId::EVERYONE)?.map_or(Permissions::empty(), |r| r.permissions);
        let owner = communities::get(conn, c)?.and_then(|r| r.owner_member_id);
        let policy = admission::get(conn, c)?;
        let lockdown = audit::active_lockdown(conn, c, now)?;
        let newcomer = member.admission.newcomer(
            policy
                .as_ref()
                .map_or(Permissions::empty(), |p| p.newcomer_restrictions),
        );
        let waiting_ms = member
            .admission
            .waiting_ms(policy.map_or(0, |p| p.waiting_period_s.saturating_mul(1000)));
        Ok(Some(Self {
            community: c,
            is_owner: owner == Some(m),
            member,
            roles: held,
            everyone,
            newcomer,
            waiting_ms,
            forced_slowmode_s: lockdown.map_or(0, |(_, s)| s),
            lockdown: lockdown.map(|(l, _)| l),
        }))
    }

    /// The member id.
    #[must_use]
    pub const fn id(&self) -> MemberId {
        self.member.member_id
    }

    /// The membership state.
    #[must_use]
    pub const fn state(&self) -> MembershipState {
        self.member.state
    }

    /// The resolver for this member at `now` (permissions §3).
    #[must_use]
    pub fn resolver(&self, now: u64) -> Resolver<'_> {
        let subject = Subject {
            id: self.member.member_id,
            is_owner: self.is_owner,
            state: self.member.state,
            roles: &self.roles,
            timeout_until_ms: self.member.timeout_until,
            admitted_at_ms: self.member.joined_at.unwrap_or(self.member.requested_at),
        };
        let ctx = Context {
            now_ms: now,
            everyone: self.everyone,
            newcomer_restrictions: self.newcomer,
            waiting_period_ms: self.waiting_ms,
            lockdown: self.lockdown.as_ref(),
        };
        Resolver::new(subject, &ctx)
    }

    /// The member as the management hierarchy sees it.
    #[must_use]
    pub fn party(&self, now: u64) -> Party {
        self.resolver(now).party()
    }
}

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
        let c = self.community;
        let Some(member) = members::get(conn, c, m)? else {
            return Ok(None);
        };
        let held = member_roles::list(conn, c, m)?
            .into_iter()
            .filter_map(|id| self.roles.get(&id).copied())
            .collect();
        Ok(Some(Actor {
            community: c,
            is_owner: self.owner == Some(m),
            newcomer: member.admission.newcomer(self.newcomer),
            waiting_ms: member.admission.waiting_ms(self.waiting_ms),
            member,
            roles: held,
            everyone: self.everyone,
            forced_slowmode_s: self.lockdown.map_or(0, |(_, s)| s),
            lockdown: self.lockdown.map(|(l, _)| l),
        }))
    }
}
