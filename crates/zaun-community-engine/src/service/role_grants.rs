//! The data behind "may `A` grant role `R`" (permissions §4.2, §4.7; F2): every override of
//! `R` in effect in a channel, with `chp(A, ch)` there. The comparison itself is the protocol's
//! [`overrides_held`](zaun_community_protocol::permissions::grants::overrides_held).

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{CommunityId, RoleId};
use zaun_community_protocol::permissions::{ChannelOverride, Grant, OverrideTarget, Role};

use crate::service::{Actor, ChannelView};

/// Roles about to be granted by one actor, each with its channel overrides.
#[derive(Debug, Default)]
pub(crate) struct Grants {
    roles: Vec<Role>,
    overrides: Vec<Vec<ChannelOverride>>,
}

impl Grants {
    /// Loads the overrides of `roles` in `c` as `actor` sees them at `now`. An exempt actor
    /// (owner or administrator) and roles without any override skip the channel scan.
    ///
    /// # Errors
    /// SQLite errors.
    pub(crate) fn load(
        tx: &Connection,
        c: CommunityId,
        actor: &Actor,
        roles: Vec<Role>,
        now: u64,
    ) -> rusqlite::Result<Self> {
        let mut overrides = vec![Vec::new(); roles.len()];
        let party = actor.party(now);
        let mut any = false;
        for r in &roles {
            any |= has_overrides(tx, c, r.id)?;
        }
        if party.is_owner || party.is_admin || !any {
            return Ok(Self { roles, overrides });
        }
        let resolver = actor.resolver(now);
        for view in ChannelView::all(tx, c)? {
            let input = view.input();
            let effective = input.effective_overrides();
            let mut chp = None;
            for (r, list) in roles.iter().zip(overrides.iter_mut()) {
                let target = OverrideTarget::Role(r.id);
                for o in effective.iter().filter(|o| o.target == target) {
                    let chp = *chp.get_or_insert_with(|| resolver.channel(&input).effective);
                    list.push(ChannelOverride {
                        allow: o.allow,
                        deny: o.deny,
                        kind: view.rec.kind,
                        chp,
                    });
                }
            }
        }
        Ok(Self { roles, overrides })
    }

    /// The roles with their overrides, in load order.
    #[must_use]
    pub(crate) fn list(&self) -> Vec<Grant<'_>> {
        self.roles
            .iter()
            .zip(&self.overrides)
            .map(|(role, o)| Grant {
                role: *role,
                overrides: o,
            })
            .collect()
    }

    /// The roles, in load order.
    #[must_use]
    pub(crate) fn roles(&self) -> &[Role] {
        &self.roles
    }
}

/// Whether any channel or category stores an override for role `r`.
fn has_overrides(tx: &Connection, c: CommunityId, r: RoleId) -> rusqlite::Result<bool> {
    tx.prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM permission_overwrites WHERE community_id = ?1 \
         AND target_kind = 'role' AND target_id = ?2)",
    )?
    .query_row(params![c.as_bytes(), r.as_bytes()], |row| row.get(0))
}
