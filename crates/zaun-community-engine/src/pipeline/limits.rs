//! Rate limits in the pipeline (specification §6.1, §8.9, §11, §12): every check runs before
//! the handler, so nothing persistent is allocated for a refused command. Persisted quotas are
//! counted after the handler succeeds, in the same transaction; the pending cap is checked
//! after it, and exceeding it rolls everything back.

use rusqlite::Connection;
use serde_json::Value;
use zaun_community_protocol::command::Command;
use zaun_community_protocol::envelope::{ErrorBody, RateCategory, RateScope};
use zaun_community_protocol::model::MembershipState;

use crate::pipeline::step::{Input, TxErr};
use crate::repo::{admission, invites};
use crate::service::Actor;
use crate::service::ratelimit::limiter::Limiter;
use crate::service::ratelimit::plan::{Sender, charges, commands, invite_hash};
use crate::service::ratelimit::quota::{self as rl_quota, Quota};
use crate::service::ratelimit::standing::Standing;
use crate::transport::TransportRef;
use crate::{CreationPolicy, Engine};

/// The most pending members per community (§12), whatever the policy says.
const PENDING_MAX: u32 = 1_000;
/// `retry_after_ms` of a full approval queue.
const PENDING_RETRY_MS: u64 = 60_000;

impl Engine {
    /// The `commands` charge of an envelope of type `kind` from `tref` (see [`commands`]).
    ///
    /// # Errors
    /// `RATE_LIMITED{category: "commands"}`.
    pub(super) fn charge_commands(
        &mut self,
        tref: &TransportRef,
        kind: &str,
        now: u64,
    ) -> Result<(), ErrorBody> {
        let Some(conn) = self.conns.get(tref) else {
            return Ok(());
        };
        let sender = Sender {
            conn: conn.conn_id,
            member: conn.binding,
        };
        self.guard.limiter.charge(&commands(sender, kind), now)
    }
}

/// Category buckets and persisted quotas of `cmd`, before its handler runs. Returns the
/// quotas to count when it succeeds.
pub(super) fn before(
    tx: &Connection,
    limiter: &mut Limiter,
    inp: &Input<'_>,
    cmd: &Command,
    actor: Option<&Actor>,
) -> Result<Vec<Quota>, TxErr> {
    let sender = Sender {
        conn: inp.session.conn_id,
        member: inp.session.binding,
    };
    let community = inp.session.binding.map(|b| b.0).or(inp.env.community_id);
    let channel = inp.env.channel_id.or_else(|| cmd.channel_id());
    let standing = Standing::of(tx, actor, cmd, inp.now)?;
    limiter
        .charge(&charges(cmd, sender, standing, community, channel), inp.now)
        .map_err(TxErr::Early)?;
    let mut quotas = Vec::new();
    match (cmd, community) {
        (Command::InviteRedeem(b), Some(c)) => {
            if let Some(p) = admission::get(tx, c)? {
                quotas.push(Quota::Community(
                    c,
                    p.joins_per_hour,
                    RateCategory::InviteRedeem,
                ));
            }
            if let Some(i) = invites::by_secret(tx, c, &invite_hash(&b.invite_secret))? {
                quotas.push(Quota::Invite(i.invite_id));
            }
        }
        (Command::MembershipRequest(_), Some(c)) => {
            if let Some(p) = admission::get(tx, c)? {
                let k = RateCategory::MembershipRequest;
                quotas.push(Quota::Community(c, p.joins_per_hour, k));
            }
            quotas.push(Quota::RequestHost);
        }
        (Command::CommunityCreate(_), _) if inp.host.creation == CreationPolicy::Open => {
            quotas.push(Quota::CreateHost);
        }
        _ => {}
    }
    for q in &quotas {
        rl_quota::check(tx, *q, &limiter.rules, inp.host.id, inp.now)?.map_err(TxErr::Early)?;
    }
    Ok(quotas)
}

/// After a successful handler: the pending cap (§8.9) and the quota counts.
pub(super) fn after(
    tx: &Connection,
    limiter: &Limiter,
    inp: &Input<'_>,
    cmd: &Command,
    body: &Value,
    quotas: &[Quota],
) -> Result<(), TxErr> {
    let admitting = matches!(
        cmd,
        Command::InviteRedeem(_) | Command::MembershipRequest(_)
    );
    let pending = serde_json::to_value(MembershipState::Pending)?;
    if admitting
        && body.get("state") == Some(&pending)
        && let Some(c) = inp.env.community_id
    {
        let cap = admission::get(tx, c)?.map_or(PENDING_MAX, |p| p.pending_cap.min(PENDING_MAX));
        let count: u32 = tx.query_row(
            "SELECT count(*) FROM members WHERE community_id = ?1 AND state = 'pending'",
            [c.as_bytes()],
            |row| row.get(0),
        )?;
        if count > cap {
            return Err(TxErr::Early(ErrorBody::rate_limited(
                PENDING_RETRY_MS,
                RateScope::Community,
                Some(RateCategory::MembershipRequest),
            )));
        }
    }
    for q in quotas {
        rl_quota::add(tx, *q, &limiter.rules, inp.host.id, inp.now)?;
    }
    Ok(())
}
