//! `e2ee.commit` (specification §8.18): the next epoch of an encrypted channel's group.

use zaun_community_protocol::command::e2ee::{Commit, Committed};
use zaun_community_protocol::crypto::mls::ds::{DsError, HostGroup};
use zaun_community_protocol::error_code::ErrorCode;
use zaun_community_protocol::event::{E2eeCommitted, E2eeKeyPackagesLow, E2eeWelcome};
use zaun_community_protocol::limits::{
    E2EE_ADDS_PER_COMMIT, E2EE_KEY_PACKAGES_LOW, E2EE_MEMBERS_MAX,
};

use crate::prelude::*;
use crate::repo::e2ee::{self, GroupRecord};
use crate::service::e2ee::announce;
use crate::service::e2ee::roster::{channel_of, compute, encrypted_channel};

fn bad(field: &'static str) -> ServiceError {
    ErrorBody::bad_request(Some(field)).into()
}

/// `EPOCH_STALE`: the client catches up on `e2ee.committed` and tries again.
pub(crate) fn stale() -> ServiceError {
    ErrorBody::new(ErrorCode::EpochStale, "made in another epoch").into()
}

/// `e2ee.commit`: checks the commit against the group's public state and the channel's
/// roster, applies it, and sends `e2ee.committed` on the channel stream and `e2ee.welcome` to
/// each added member. A commit either removes members who may no longer view the channel
/// (with an update path) or adds up to three who may, with the key packages the host set aside.
///
/// # Errors
/// `EPOCH_STALE`, `BAD_REQUEST{commit|group_info|welcome}`, `FORBIDDEN` (not in the group),
/// `NOT_FOUND`, `INTERNAL`.
pub fn commit(ctx: &mut Ctx<'_>, body: &Commit) -> Handled {
    let ch = channel_of(ctx, body.channel_id)?;
    let view = encrypted_channel(ctx, ch)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let c = ctx.community()?;
    let me = ctx.actor()?.id();
    let rec =
        e2ee::group(ctx.tx, c, ch)?.ok_or_else(|| ServiceError::from(ErrorBody::not_found()))?;
    if !e2ee::members(ctx.tx, c, ch)?.contains(&me) {
        return Err(ErrorBody::forbidden(None, None).into());
    }
    if body.epoch != rec.epoch {
        return Err(stale());
    }
    let mut host =
        HostGroup::load(ch, &rec.state).map_err(|e| ServiceError::Internal(e.to_string()))?;
    let staged = host.stage(&body.commit.0).map_err(|e| match e {
        DsError::Stale => stale(),
        DsError::Storage => ServiceError::Internal(e.to_string()),
        DsError::Malformed(_) | DsError::Invalid(_) => bad("commit"),
    })?;
    if staged.committer != me {
        return Err(bad("commit"));
    }
    let roster = compute(ctx.tx, c, ch, ctx.now_ms)?;
    if !staged.removes.is_empty() {
        // Removals first, alone, with an update path: the removed lose the new epoch's keys.
        if !staged.adds.is_empty()
            || !staged.has_path
            || staged.removes.iter().any(|m| !roster.remove.contains(m))
        {
            return Err(bad("commit"));
        }
    } else {
        // Additions of members the roster lists, with the key packages set aside for them.
        if staged.adds.len() > E2EE_ADDS_PER_COMMIT || body.welcome.is_none() {
            return Err(bad("commit"));
        }
        for (m, kp) in &staged.adds {
            let due = roster
                .add
                .iter()
                .any(|d| d.member_id == *m && d.key_package.0 == *kp);
            if !due {
                return Err(bad("commit"));
            }
        }
        let mut seen = staged.adds.iter().map(|(m, _)| *m).collect::<Vec<_>>();
        seen.sort_unstable();
        seen.dedup();
        if seen.len() != staged.adds.len()
            || roster.members.len() + staged.adds.len() > E2EE_MEMBERS_MAX
        {
            return Err(bad("commit"));
        }
    }
    let committer = staged.committer;
    let added: Vec<_> = staged.adds.clone();
    host.merge(staged, &body.group_info.0)
        .map_err(|e| match e {
            DsError::Storage => ServiceError::Internal(e.to_string()),
            _ => bad("group_info"),
        })?;
    let epoch = host.epoch();
    let members: Vec<_> = host
        .members()
        .into_iter()
        .map(|m| (m.member, m.leaf))
        .collect();
    let state = host
        .to_bytes()
        .map_err(|e| ServiceError::Internal(e.to_string()))?;
    let next = GroupRecord {
        epoch,
        state,
        group_info: body.group_info.0.clone(),
    };
    e2ee::put_group(ctx.tx, c, ch, &next, &members, ctx.now_ms)?;
    if !added.is_empty() {
        // The joiners' tree, kept for them to fetch even after the group moves on.
        let tree = host
            .tree()
            .map_err(|e| ServiceError::Internal(e.to_string()))?;
        e2ee::put_tree(ctx.tx, c, ch, epoch, &tree, 16)?;
    }
    let sequence = ctx.emit_channel(
        ch,
        &Event::E2eeCommitted(E2eeCommitted {
            epoch,
            committer,
            commit: body.commit.clone(),
        }),
    )?;
    if let Some(welcome) = &body.welcome {
        for (m, kp) in &added {
            e2ee::consume(ctx.tx, c, *m, kp)?;
            ctx.emit_member(
                &Audience::Members(vec![*m]),
                &Event::E2eeWelcome(E2eeWelcome {
                    channel_id: ch,
                    epoch,
                    welcome: welcome.clone(),
                }),
            )?;
            let held = e2ee::unreserved(ctx.tx, c, *m)?;
            if usize::try_from(held).unwrap_or(0) < E2EE_KEY_PACKAGES_LOW {
                ctx.emit_live(
                    Audience::Members(vec![*m]),
                    &Event::E2eeKeyPackagesLow(E2eeKeyPackagesLow { held }),
                )?;
            }
        }
    }
    // Whatever is still due (more additions than one commit takes).
    announce(ctx, c, ch)?;
    ok(&Committed { epoch, sequence })
}
