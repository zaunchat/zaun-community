//! `community.descriptor.publish` (specification §8.1, §4.3, §4.6).

use serde_json::{Map, json};
use zaun_community_protocol::command::community::{DescriptorPublish, Published};
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::event::{DescriptorUpdated, Event};
use zaun_community_protocol::json::SignedJson;
use zaun_community_protocol::signed::{
    CommunityDescriptor, Signed, SignedObject, validate_descriptor, validate_pair,
};

use super::checks::{accepted_state, icon, operates, owner_of, record, refusal};
use super::{chain, operated, store};
use crate::repo::communities::{self, CommunityRecord};
use crate::service::{Audience, Ctx, END_GRACE_MS, Handled, ServiceError, ok};

/// `community.descriptor.publish`: the owner only. The new descriptor (and the given or
/// stored delegation) must be valid under §4.3 against the host's stored state, with the
/// rotation chain extended by at most the descriptor's embedded rotation, and a higher
/// revision. Stores the revision, the icon and the owner binding, tells the admitted members
/// (`community.descriptor_updated`) and audits. When the delegation no longer lets this host
/// operate the community (another host, missing scopes, or none), the community is suspended
/// here and every binding ends after commit.
///
/// # Errors
/// `FORBIDDEN` (not the owner), `INVALID_SIGNATURE`, `CONFLICT{stale_revision}`,
/// `BAD_REQUEST{descriptor|icon}`, `HOST_NOT_AUTHORIZED`, `INTERNAL`.
pub(super) fn publish(ctx: &mut Ctx<'_>, body: &DescriptorPublish) -> Handled {
    let (c, rec) = operated(ctx)?;
    if !ctx.actor()?.is_owner {
        return Err(ErrorBody::forbidden(None, None).into());
    }
    let current = chain::decode(&rec.descriptor)?;
    let mut links = chain::stored(ctx.tx, c)?;
    let state = accepted_state(&rec, &current, &links);
    // SPEC: the body carries no chain, so the only new rotation the host can learn is the
    // one embedded in the descriptor (§4.1 field 5). It is read before the descriptor's
    // signature is checked only to build the candidate chain, which `validate_*` then
    // verifies link by link (§4.6) together with the descriptor.
    let candidate = CommunityDescriptor::decode_unverified(&body.descriptor.bytes)
        .map_err(|_| ErrorBody::invalid_signature("descriptor"))?;
    if let Some(link) = candidate.rotations.last()
        && links.last().map(|l| &l.bytes) != Some(&link.bytes)
    {
        links.push(link.clone());
    }
    let stored = SignedJson {
        bytes: rec.delegation.clone(),
        sig: rec.delegation_sig.clone(),
    };
    let given = body.delegation.as_ref().unwrap_or(&stored);
    let (descriptor, delegation) = if candidate.delegation.is_some() {
        let pair = validate_pair(
            &c,
            &body.descriptor,
            given,
            &links,
            Some(&state),
            ctx.now_ms,
        )
        .map_err(refusal)?;
        (pair.descriptor().clone(), Some(pair.delegation().clone()))
    } else {
        // SPEC: a descriptor without a delegation suspends the community (§4.1 field 21,
        // §4.3): it is accepted on rule 1 and rule 5 alone, and this host stops operating.
        let valid =
            validate_descriptor(&c, &body.descriptor, &links, Some(&state)).map_err(refusal)?;
        (valid.descriptor().clone(), None)
    };
    let d = descriptor.object();
    if d.revision <= rec.revision {
        return Err(ErrorBody::conflict(Reason::StaleRevision).into());
    }
    let owner = owner_of(ctx.tx, c, d)?;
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
