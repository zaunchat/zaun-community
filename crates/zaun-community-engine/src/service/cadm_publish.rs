//! `community.descriptor.publish` (specification §8.1, §4.3, §4.6).

use serde_json::{Map, json};
use zaun_community_protocol::command::community::{DescriptorPublish, Published};
use zaun_community_protocol::crypto;
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::event::{DescriptorUpdated, Event};
use zaun_community_protocol::json::SignedJson;
use zaun_community_protocol::signed::{Signed, claimed_embedded_rotation, validate_descriptor};

use crate::repo::communities::{self, CommunityRecord};
use crate::service::community_admin::checks::{
    accepted_state, icon, operates, owner_of, record, refusal,
};
use crate::service::{Audience, Ctx, END_GRACE_MS, Handled, ServiceError, ok};
use crate::{
    repo::communities::admin as store,
    service::community_admin::{chain, operated},
};

/// `community.descriptor.publish`: the owner, or (recovery) the member whose key a
/// descriptor that extends the rotation chain names as owner. The new descriptor (and the
/// given or stored delegation) must be valid under §4.3 against the host's stored state, with
/// the rotation chain extended by at most the descriptor's embedded rotation, and a higher
/// revision unless the chain grew (a longer chain supersedes any revision, §4.6). Stores the
/// revision, the icon and the owner binding, tells the admitted members
/// (`community.descriptor_updated`) and audits. When the delegation no longer lets this host
/// operate the community (another host, missing scopes, or none), the community is suspended
/// here and every binding ends after commit.
///
/// # Errors
/// `FORBIDDEN` (not the owner), `INVALID_SIGNATURE`, `CONFLICT{stale_revision}`,
/// `BAD_REQUEST{descriptor|icon}`, `HOST_NOT_AUTHORIZED`, `INTERNAL`.
pub(super) fn publish(ctx: &mut Ctx<'_>, body: &DescriptorPublish) -> Handled {
    let (c, rec) = operated(ctx)?;
    let current = chain::decode(&rec.descriptor)?;
    let mut links = chain::stored(ctx.tx, c)?;
    let state = accepted_state(&rec, &current, &links);
    // SPEC: the body carries no chain, so the only new rotation the host can learn is the
    // one embedded in the descriptor (§4.1 field 7). Only that field is read before the
    // descriptor's signature is checked (§3.6), to build the candidate chain, which
    // `validate_descriptor` then verifies link by link (§4.6) together with the descriptor.
    let mut recovery = false;
    if let Ok(Some(link)) = claimed_embedded_rotation(&body.descriptor.bytes)
        && links.last().map(|l| &l.bytes) != Some(&link.bytes)
    {
        recovery = link
            .claimed_new_root()
            .is_ok_and(|k| crypto::next_root_hash(&k) == current.next_root_hash);
        links.push(link);
    }
    let actor = ctx.actor()?;
    let (is_owner, member) = (actor.is_owner, actor.member.member_id);
    // A non-owner may only publish a recovery: a new rotation revealing the committed key.
    // Checked cheaply here (one hash, no signature), and for real once the chain verified.
    if !is_owner && !recovery {
        return Err(ErrorBody::forbidden(None, None).into());
    }
    let stored = SignedJson {
        bytes: rec.delegation.clone(),
        sig: rec.delegation_sig.clone(),
    };
    let given = body.delegation.as_ref().unwrap_or(&stored);
    let valid = validate_descriptor(&c, &body.descriptor, &links, Some(&state)).map_err(refusal)?;
    let rotated = valid.rotated();
    let (descriptor, delegation) = if valid.descriptor().object().delegation.is_some() {
        let pair = valid
            .with_delegation(given, Some(&state), ctx.now_ms)
            .map_err(refusal)?;
        (pair.descriptor().clone(), Some(pair.delegation().clone()))
    } else {
        // SPEC: a descriptor without a delegation suspends the community (§4.1 field 23,
        // §4.3): it is accepted on rule 1 and rule 5 alone, and this host stops operating.
        (valid.descriptor().clone(), None)
    };
    let d = descriptor.object();
    // SPEC: §4.6 recovery: a longer chain supersedes the old root's descriptors whatever
    // their revision (the old root may have raised it out of reach). The revision must
    // still be one this host has not stored (the history is keyed by revision, and keeps
    // the superseded revisions).
    let stale =
        (!rotated && d.revision <= rec.revision) || store::has_revision(ctx.tx, c, d.revision)?;
    if stale {
        return Err(ErrorBody::conflict(Reason::StaleRevision).into());
    }
    let owner = owner_of(ctx.tx, c, d)?;
    // Recovery by a non-owner: the descriptor, signed by the revealed recovery key, must
    // name the publisher's own member key as owner.
    if !is_owner && !(rotated && owner == member) {
        return Err(ErrorBody::forbidden(None, None).into());
    }
    icon(ctx.tx, c, d.icon, body.icon.as_deref())?;
    let operating = delegation
        .as_ref()
        .is_some_and(|g| operates(ctx.host, g.object()));
    let new = record(&rec, &descriptor, delegation.as_ref(), owner, operating);
    store::replace(ctx.tx, c, &new)?;
    communities::insert_history(ctx.tx, c, &new, ctx.now_ms)?;
    let event = Event::DescriptorUpdated(DescriptorUpdated {
        descriptor: descriptor.to_json(),
        delegation: delegation.as_ref().map_or(stored, Signed::to_json),
    });
    // SPEC: §9.2 gives no audience; every admitted member. Pending and suspended members
    // read the descriptor with `community.get` or in the next welcome.
    ctx.emit_member(&Audience::Admitted { except: None }, &event)?;
    audit(ctx, &rec, &new)?;
    if !operating {
        store::end_bindings(ctx.tx, c, ctx.now_ms.saturating_add(END_GRACE_MS))?;
        ctx.changes.end_community = Some(c);
    }
    ok(&Published {
        revision: d.revision,
    })
}

/// `community.descriptor_publish`: the revision, and the delegation epoch, owner and state
/// when they changed.
fn audit(
    ctx: &mut Ctx<'_>,
    old: &CommunityRecord,
    new: &CommunityRecord,
) -> Result<(), ServiceError> {
    let mut changes = Map::new();
    changes.insert("revision".into(), json!([old.revision, new.revision]));
    if old.delegation_epoch != new.delegation_epoch {
        let epochs = json!([old.delegation_epoch, new.delegation_epoch]);
        changes.insert("delegation_epoch".into(), epochs);
    }
    if old.owner_member_id != new.owner_member_id {
        let owners = json!([old.owner_member_id, new.owner_member_id]);
        changes.insert("owner_id".into(), owners);
    }
    if old.state != new.state {
        let states = json!([old.state.as_str(), new.state.as_str()]);
        changes.insert("state".into(), states);
    }
    ctx.audit(
        "community.descriptor_publish",
        ("community", None),
        None,
        None,
        &changes.into(),
    )?;
    Ok(())
}
