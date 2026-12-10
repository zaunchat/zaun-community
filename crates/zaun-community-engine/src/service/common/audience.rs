//! Who receives a member-stream or live event (specification §9.2).

use rusqlite::Connection;
use zaun_community_protocol::model::MembershipState as S;

use crate::prelude::*;
use crate::repo::members::state as member_state;
use crate::service::CommunityScope;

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
    /// Who hears about a voice channel's joins, leaves and changes (§8.12): its admitted
    /// viewers and `also` (in any bound state), without `except`; ordered by id. Pushed live,
    /// it is resolved among the members online only.
    Watchers {
        /// The voice channel.
        channel: ChannelId,
        /// Its participants and others who hear too.
        also: Vec<MemberId>,
        /// Members left out.
        except: Vec<MemberId>,
    },
}

impl Audience {
    /// The membership states (and the member left out) that make up this audience when it
    /// is whole states, as [`resolve`] reads them; `None` when it needs each member's
    /// permissions or names a list.
    #[must_use]
    pub fn whole_states(&self) -> Option<(&'static [S], Option<MemberId>)> {
        match self {
            Self::Bound => Some((&[S::Pending, S::Probation, S::Active, S::Suspended], None)),
            Self::Admitted { except } => Some((&[S::Probation, S::Active], *except)),
            Self::ChannelViewers(_)
            | Self::Members(_)
            | Self::Permission(_)
            | Self::Watchers { .. } => None,
        }
    }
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
            let mut out = Vec::with_capacity(list.len());
            for &m in list {
                if in_states(conn, c, m, BOUND)? {
                    out.push(m);
                }
            }
            out
        }
        Audience::Watchers {
            channel,
            also,
            except,
        } => {
            let mut out = match ChannelView::load(conn, c, *channel)? {
                Some(view) => filter(conn, c, ADMITTED, now, |a| view.visible_to(a, now))?,
                None => Vec::new(),
            };
            for &m in also {
                if in_states(conn, c, m, BOUND)? {
                    out.push(m);
                }
            }
            watchers_order(out, except)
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
    let in_states = |m: MemberId, states: &[S]| in_states(conn, c, m, states);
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
        Audience::Watchers {
            channel,
            also,
            except,
        } => {
            if let Some(view) = ChannelView::load(conn, c, *channel)? {
                filter_among(conn, c, ADMITTED, now, candidates, &mut out, |a| {
                    view.visible_to(a, now)
                })?;
            }
            for &m in also {
                if candidates.contains(&m) && in_states(m, BOUND)? {
                    out.push(m);
                }
            }
            return Ok(watchers_order(out, except));
        }
    }
    Ok(out)
}

/// Whether member `m` of `c` is in one of `states`: one indexed row.
fn in_states(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    states: &[S],
) -> rusqlite::Result<bool> {
    Ok(member_state::state_of(conn, c, m)?.is_some_and(|s| states.contains(&s)))
}

/// [`Audience::Watchers`]' members: by id, once each, without `except`.
fn watchers_order(mut out: Vec<MemberId>, except: &[MemberId]) -> Vec<MemberId> {
    out.sort_unstable();
    out.dedup();
    out.retain(|m| !except.contains(m));
    out
}

/// [`filter`] over `candidates` only, appending to `out`; their rows are read at once.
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
    let actors = scope.actors(conn, candidates)?;
    for m in candidates {
        if let Some(actor) = actors.get(m)
            && states.contains(&actor.state())
            && keep(actor)
        {
            out.push(*m);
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
    let scope = CommunityScope::load(conn, c, now)?;
    let ids = member_state::ids_in(conn, c, states)?;
    let mut out = Vec::new();
    // A thousand members' rows at a time, so a large community is never all in memory.
    for chunk in ids.chunks(1024) {
        let actors = scope.actors(conn, chunk)?;
        out.extend(chunk.iter().filter(|m| actors.get(m).is_some_and(&keep)));
    }
    Ok(out)
}
