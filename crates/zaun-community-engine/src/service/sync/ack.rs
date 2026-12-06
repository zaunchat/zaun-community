//! `sync.ack` (specification §10.5).

use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::command::sync::Ack;

use crate::service::{Ctx, Handled, ok};

/// `sync.ack`: frees the in-flight window with the cursors (forward only, §10.5); the member
/// cursor is written later (`pipeline/ack.rs`). Not idempotency-recorded. A bound, live
/// connection's ack does not come here (`Engine::fast_ack`); this answers the others.
///
/// # Errors
/// `INTERNAL`.
pub fn ack(ctx: &mut Ctx<'_>, body: &Ack) -> Handled {
    ctx.actor()?;
    let channels: Vec<_> = body
        .channels
        .iter()
        .map(|x| (x.channel_id, x.seq))
        .collect();
    ctx.changes.ack = Some((body.member, channels));
    ok(&Empty {})
}
