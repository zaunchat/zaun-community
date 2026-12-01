//! Who receives a member-stream or live event (specification §9.2).

use rusqlite::Connection;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};
use zaun_community_protocol::model::MembershipState as S;

use super::{Actor, ChannelView, CommunityScope};
use crate::repo::member_state;

/// A set of members, resolved against current state when the event is journaled (member
/// stream) or pushed (live).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audience {
    /// Every member with a binding: `pending`, `probation`, `active`, `suspended`.
    Bound,
    /// `probation` and `active` members, except `except`.
    Admitted {
        /// A member left out (usually the subject, who learns from its response).
        except: Option<MemberId>,
    },
    /// Admitted members who can view the channel (permissions §3.1).
    ChannelViewers(ChannelId),
    /// Exactly these members (in any bound state).
    Members(Vec<MemberId>),
    /// Admitted members whose community permissions contain these bits.
    Permission(Permissions),
}

/// The members of `c` in `audience` at `now`, ordered by id.
///
/// # Errors
/// SQLite errors.
pub fn resolve(
    conn: &Connection,
    c: CommunityId,
    audience: &Audience,
    now: u64,
) -> rusqlite::Result<Vec<MemberId>> {
    const BOUND: &[S] = &[S::Pending, S::Probation, S::Active, S::Suspended];
    const ADMITTED: &[S] = &[S::Probation, S::Active];
    Ok(match audience {
        Audience::Bound => member_state::ids_in(conn, c, BOUND)?,
        Audience::Admitted { except } => member_state::ids_in(conn, c, ADMITTED)?
            .into_iter()
            .filter(|m| Some(*m) != *except)
            .collect(),
        Audience::Members(list) => {
            let bound = member_state::ids_in(conn, c, BOUND)?;
            list.iter().copied().filter(|m| bound.contains(m)).collect()
        }
        Audience::ChannelViewers(ch) => {
            let Some(view) = ChannelView::load(conn, c, *ch)? else {
                return Ok(Vec::new());
            };
            filter(conn, c, ADMITTED, now, |a| view.visible_to(a, now))?
        }
        Audience::Permission(bits) => filter(conn, c, ADMITTED, now, |a| {
            a.resolver(now).community().has(*bits)
        })?,
    })
}

/// [`resolve`] restricted to `candidates`: the same members as `resolve(..)` keeps of
/// `candidates`, reading only the candidates' rows. For pushing a live event to the members
/// online, whatever the size of the community.
///
/// Members in no state that `resolve` would keep, and candidates that are not members, are
/// left out. For [`Audience::Members`] the list's order and repetitions are kept, as
/// `resolve` keeps them; otherwise the order is that of `candidates`.
///
/// # Errors
/// SQLite errors.
pub fn resolve_among(
    conn: &Connection,
    c: CommunityId,
    audience: &Audience,
    now: u64,
    candidates: &[MemberId],
) -> rusqlite::Result<Vec<MemberId>> {
    const BOUND: &[S] = &[S::Pending, S::Probation, S::Active, S::Suspended];
    const ADMITTED: &[S] = &[S::Probation, S::Active];
    let in_states = |m: MemberId, states: &[S]| -> rusqlite::Result<bool> {
        Ok(member_state::state_of(conn, c, m)?.is_some_and(|s| states.contains(&s)))
    };
    let mut out = Vec::new();
    match audience {
        Audience::Bound => {
            for &m in candidates {
                if in_states(m, BOUND)? {
                    out.push(m);
                }
            }
        }
        Audience::Admitted { except } => {
            for &m in candidates {
                if Some(m) != *except && in_states(m, ADMITTED)? {
                    out.push(m);
                }
            }
        }
        Audience::Members(list) => {
            for &m in list {
                if candidates.contains(&m) && in_states(m, BOUND)? {
                    out.push(m);
                }
            }
        }
        Audience::ChannelViewers(ch) => {
            let Some(view) = ChannelView::load(conn, c, *ch)? else {
                return Ok(out);
            };
            filter_among(conn, c, ADMITTED, now, candidates, &mut out, |a| {
                view.visible_to(a, now)
            })?;
        }
        Audience::Permission(bits) => {
            filter_among(conn, c, ADMITTED, now, candidates, &mut out, |a| {
                a.resolver(now).community().has(*bits)
            })?;
        }
    }
    Ok(out)
}

/// [`filter`] over `candidates` only, appending to `out`.
fn filter_among(
    conn: &Connection,
    c: CommunityId,
    states: &[S],
    now: u64,
    candidates: &[MemberId],
    out: &mut Vec<MemberId>,
    keep: impl Fn(&Actor) -> bool,
) -> rusqlite::Result<()> {
    if candidates.is_empty() {
        return Ok(());
    }
    let scope = CommunityScope::load(conn, c, now)?;
    for &m in candidates {
        if let Some(actor) = scope.actor(conn, m)?
            && states.contains(&actor.state())
            && keep(&actor)
        {
            out.push(m);
        }
    }
    Ok(())
}

fn filter(
    conn: &Connection,
    c: CommunityId,
    states: &[S],
    now: u64,
    keep: impl Fn(&Actor) -> bool,
) -> rusqlite::Result<Vec<MemberId>> {
    let mut out = Vec::new();
    let scope = CommunityScope::load(conn, c, now)?;
    for m in member_state::ids_in(conn, c, states)? {
        if let Some(actor) = scope.actor(conn, m)?
            && keep(&actor)
        {
            out.push(m);
        }
    }
    Ok(out)
}
