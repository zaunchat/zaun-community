//! Rate limits in the pipeline (specification §6.1, §8.9, §11, §12): every check runs before
//! the handler, so nothing persistent is allocated for a refused command. Persisted quotas are
//! counted after the handler succeeds, in the same transaction; the pending cap is checked
//! after it, and exceeding it rolls everything back.

use rusqlite::Connection;
use serde_json::Value;
use zaun_community_protocol::command::Command;
use zaun_community_protocol::envelope::{ErrorBody, RateCategory, RateScope, Reason};
use zaun_community_protocol::error_code::ErrorCode;
use zaun_community_protocol::ids::{CommunityId, MemberId};
use zaun_community_protocol::model::MembershipState;

use crate::pipeline::step::{Input, TxErr};
use crate::repo::{admission, attachments, invites};
use crate::service::Actor;
use crate::service::ratelimit::dupes::{Prints, fingerprint, shape};
use crate::service::ratelimit::limiter::{Limiter, Who};
use crate::service::ratelimit::load::BULK;
use crate::service::ratelimit::plan::{Sender, charges, commands, invite_hash};
use crate::service::ratelimit::quota::{self, Quota};
use crate::service::ratelimit::standing::Standing;
use crate::transport::TransportRef;
use crate::{CreationPolicy, Engine};

/// The most pending members per community (§12), whatever the policy says.
const PENDING_MAX: u32 = 1_000;
/// `retry_after_ms` of a full approval queue.
const PENDING_RETRY_MS: u64 = 60_000;
/// The longest `retry_after_ms` of an upload refused for want of a free slot: uploads end
/// at their own pace, so the member looks again soon.
const UPLOAD_RETRY_MS: u64 = 5_000;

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
            bot: conn.tref.0.starts_with(crate::bot_policy::BOT_REF_PREFIX),
        };
        self.guard.limiter.charge(&commands(sender, kind), now)
    }
}

/// A post's author, fingerprint and shape (`dupes.rs`).
type Post = ((CommunityId, MemberId), Prints);

/// What [`before`] hands to [`after`]: the quotas to count, and a post's fingerprint to note
/// once it is accepted (`dupes.rs`).
pub(super) struct Admitted {
    quotas: Vec<Quota>,
    post: Option<Post>,
}

impl Admitted {
    /// Nothing to count (a reviewed command was counted when it was held).
    pub(super) const fn none() -> Self {
        Self {
            quotas: Vec::new(),
            post: None,
        }
    }
}

/// Load shedding, repeated posts, category buckets and persisted quotas of `cmd`, before its
/// handler runs.
pub(super) fn before(
    tx: &Connection,
    limiter: &mut Limiter,
    inp: &Input<'_>,
    cmd: &Command,
    actor: Option<&Actor>,
) -> Result<Admitted, TxErr> {
    let sender = Sender {
        conn: inp.session.conn_id,
        member: inp.session.binding,
        bot: inp.session.local,
    };
    let community = inp.session.binding.map(|b| b.0).or(inp.env.community_id);
    let channel = inp.env.channel_id.or_else(|| cmd.channel_id());
    let raid = community.is_some_and(|c| limiter.raided(c, inp.now));
    let mut standing = Standing::of(tx, actor, cmd, inp.now, (&limiter.abuse, raid))?;
    standing.live = inp.live;
    let bill = charges(cmd, sender, standing, community, channel);
    if !standing.moderator
        && let Some(k) = bill.iter().map(|c| c.category).find(|k| BULK.contains(k))
    {
        limiter
            .shed_bulk(sender.who(), k, inp.now)
            .map_err(TxErr::Early)?;
    }
    let post = repeated(limiter, cmd, actor, standing, inp.now)?;
    uploading(tx, limiter, cmd, actor, standing, inp.now)?;
    limiter.charge(&bill, inp.now).map_err(TxErr::Early)?;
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
        quota::check(tx, *q, &limiter.rules, inp.host.id, inp.now)?.map_err(TxErr::Early)?;
    }
    Ok(Admitted { quotas, post })
}

/// A member's post refused as a repeat (`dupes.rs`); its fingerprint otherwise. Moderators,
/// the owner and bots post what they must.
fn repeated(
    limiter: &mut Limiter,
    cmd: &Command,
    actor: Option<&Actor>,
    standing: Standing,
    now: u64,
) -> Result<Option<Post>, TxErr> {
    let (Command::MessageSend(b), Some(a)) = (cmd, actor) else {
        return Ok(None);
    };
    // A sealed message (§8.18) has no text to compare.
    if standing.moderator || a.member.bot_id.is_some() || b.sealed.is_some() {
        return Ok(None);
    }
    let Some(fp) = fingerprint(&b.content) else {
        return Ok(None);
    };
    let prints = (fp, shape(&b.content));
    let who = (a.community, a.id());
    limiter.duplicate(who, prints, now).map_err(TxErr::Early)?;
    Ok(Some((who, prints)))
}

/// A kept upload refused while the member has as many in progress as its standing allows
/// (`uploads`, scaled like its content budgets, at least one): kept uploads still awaiting
/// or receiving their file. Each frees its slot as it is stored, fails, expires, or is
/// dropped with its member's last connection (`inbound.rs`). Relay-only uploads are taken
/// whole at once and never wait.
fn uploading(
    tx: &Connection,
    limiter: &mut Limiter,
    cmd: &Command,
    actor: Option<&Actor>,
    standing: Standing,
    now: u64,
) -> Result<(), TxErr> {
    let (Command::AttachmentUpload(b), Some(a)) = (cmd, actor) else {
        return Ok(());
    };
    let base = limiter.abuse.uploads;
    if b.file.is_some() || base == 0 {
        return Ok(());
    }
    let cap = (u64::from(base) * u64::from(standing.pct) / 100).max(1);
    let (count, next) = attachments::receiving(tx, a.community, a.id())?;
    if count < cap {
        return Ok(());
    }
    // A slot frees when an upload ends; the soonest a waiting one is dropped bounds the wait.
    let wait = next
        .map_or(UPLOAD_RETRY_MS, |at| at.saturating_sub(now))
        .clamp(1_000, UPLOAD_RETRY_MS);
    let e = ErrorBody::rate_limited_because(
        wait,
        RateScope::Member,
        Some(RateCategory::Attachments),
        Reason::Concurrent,
    );
    let who = Who::Member(a.community, a.id());
    let rule = ("member_uploads", RateCategory::Attachments);
    Err(TxErr::Early(limiter.refuse(Some(who), rule, e, now)))
}

/// A handler refused `cmd` with `e`: an invalid invitation costs the connection two more
/// redemptions and a strike, so guessing secrets slows down fast.
pub(super) fn failed(limiter: &mut Limiter, inp: &Input<'_>, cmd: &Command, e: &ErrorBody) {
    if matches!(cmd, Command::InviteRedeem(_)) && e.code == ErrorCode::InviteInvalid {
        let who = Who::Connection(inp.session.conn_id);
        limiter.penalize(who, RateCategory::InviteRedeem, 2, inp.now);
    }
}

/// After a successful handler: the pending cap (§8.9), the quota counts, the post's
/// fingerprint and the admission (`raid.rs`).
pub(super) fn after(
    tx: &Connection,
    limiter: &mut Limiter,
    inp: &Input<'_>,
    cmd: &Command,
    body: &Value,
    admitted: &Admitted,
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
    for q in &admitted.quotas {
        quota::add(tx, *q, &limiter.rules, inp.host.id, inp.now)?;
    }
    if let Some((who, fp)) = admitted.post {
        limiter.posted(who, fp, inp.now);
    }
    if admitting
        && body.get("member_id").is_some()
        && let Some(c) = inp.env.community_id
    {
        limiter.joined(c, inp.now);
    }
    Ok(())
}
