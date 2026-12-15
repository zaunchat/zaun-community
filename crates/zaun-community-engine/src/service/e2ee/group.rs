//! `e2ee.group.create` and `e2ee.group.get` (specification §8.18).

use zaun_community_protocol::command::e2ee::{Group, GroupCreate, GroupGet};
use zaun_community_protocol::command::object::Opaque;
use zaun_community_protocol::crypto::mls::ds::HostGroup;
use zaun_community_protocol::limits::E2EE_TREE_PAGE;

use crate::prelude::*;
use crate::repo::e2ee::{self, GroupRecord};
use crate::repo::members;
use crate::service::e2ee::announce;
use crate::service::e2ee::roster::{channel_of, encrypted_channel, is_hosted_bot};

/// `e2ee.group.create`: the channel's first group, its creator the only member at epoch 0.
/// The members who may view the channel are then due to be added.
///
/// # Errors
/// `CONFLICT{invalid_state}` when the channel has a group, `BAD_REQUEST`, `FORBIDDEN`,
/// `NOT_FOUND`, `INTERNAL`.
pub fn create(ctx: &mut Ctx<'_>, body: &GroupCreate) -> Handled {
    let ch = channel_of(ctx, body.channel_id)?;
    let view = encrypted_channel(ctx, ch)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let c = ctx.community()?;
    let me = ctx.actor()?.id();
    if is_hosted_bot(ctx.tx, c, me)? {
        return Err(ErrorBody::forbidden(None, None).into());
    }
    if e2ee::epoch(ctx.tx, c, ch)?.is_some() {
        return Err(ErrorBody::conflict(Reason::InvalidState).into());
    }
    let host = HostGroup::create(ch, &body.group_info.0, &body.tree.0)
        .map_err(|_| ServiceError::from(ErrorBody::bad_request(Some("group_info"))))?;
    let key = members::key(ctx.tx, c, me)?
        .ok_or_else(|| ServiceError::Internal("bound member without a key".into()))?;
    let creator = host.members();
    if !matches!(creator.as_slice(), [only] if only.member == me && only.key == key) {
        return Err(ErrorBody::bad_request(Some("tree")).into());
    }
    let state = host
        .to_bytes()
        .map_err(|e| ServiceError::Internal(e.to_string()))?;
    let rec = GroupRecord {
        epoch: 0,
        state,
        group_info: body.group_info.0.clone(),
    };
    e2ee::put_group(ctx.tx, c, ch, &rec, &[(me, creator[0].leaf)], ctx.now_ms)?;
    let tree = host
        .tree()
        .map_err(|e| ServiceError::Internal(e.to_string()))?;
    let response = page(ch, 0, &tree, &rec, 0)?;
    announce(ctx, c, ch)?;
    ok(&response)
}

/// `e2ee.group.get`: the group info and one page of the ratchet tree.
///
/// # Errors
/// `NOT_FOUND` (no group), `BAD_REQUEST{tree_offset}`, `FORBIDDEN`, `INTERNAL`.
pub fn get(ctx: &mut Ctx<'_>, body: &GroupGet) -> Handled {
    let ch = channel_of(ctx, body.channel_id)?;
    let view = encrypted_channel(ctx, ch)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let c = ctx.community()?;
    let rec =
        e2ee::group(ctx.tx, c, ch)?.ok_or_else(|| ServiceError::from(ErrorBody::not_found()))?;
    let (epoch, tree) = match body.epoch {
        Some(e) if e != rec.epoch => (
            e,
            e2ee::tree(ctx.tx, c, ch, e)?
                .ok_or_else(|| ServiceError::from(ErrorBody::not_found()))?,
        ),
        _ => {
            let host = HostGroup::load(ch, &rec.state)
                .map_err(|e| ServiceError::Internal(e.to_string()))?;
            let tree = host
                .tree()
                .map_err(|e| ServiceError::Internal(e.to_string()))?;
            (rec.epoch, tree)
        }
    };
    ok(&page(ch, epoch, &tree, &rec, body.tree_offset)?)
}

fn page(
    ch: ChannelId,
    epoch: u64,
    tree: &[u8],
    rec: &GroupRecord,
    offset: u32,
) -> Result<Group, ServiceError> {
    let start = usize::try_from(offset).unwrap_or(usize::MAX);
    if start > tree.len() {
        return Err(ErrorBody::bad_request(Some("tree_offset")).into());
    }
    let end = tree.len().min(start.saturating_add(E2EE_TREE_PAGE));
    Ok(Group {
        channel_id: ch,
        epoch,
        group_info: Opaque(rec.group_info.clone()),
        tree: Opaque(tree[start..end].to_vec()),
        tree_offset: offset,
        tree_len: u32::try_from(tree.len()).unwrap_or(u32::MAX),
    })
}
