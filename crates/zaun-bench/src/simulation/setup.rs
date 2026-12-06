//! Creating the community and admitting members through invitation redemption, all over the
//! protocol path (sessions, signed registrations, the engine's pipeline).

use zaun_community_protocol::client::member::{self, InvitePayload};
use zaun_community_protocol::client::owner::{self, DescriptorContent, HostInfo};
use zaun_community_protocol::client::{ExpectedHost, SessionConfig};
use zaun_community_protocol::command::{community, invite};

use crate::Result;
use crate::simulation::harness::Sim;

/// The owner creates the community and an unlimited invitation; returns the invitation.
///
/// # Errors
/// Any protocol or engine failure.
pub fn create(sim: &mut Sim) -> Result<InvitePayload> {
    let o = sim.add_node("owner".to_owned());
    let config = SessionConfig::new(ExpectedHost::Key(sim.host_key.clone()), None);
    let challenge = sim.connect(o, config)?;
    let now = sim.now();
    let root = owner::generate_root_key()?;
    let key = member::generate_member_key()?;
    let host = HostInfo::new(
        sim.host_key.clone(),
        vec!["simplex:/contact#/?v=2-7&smp=bench.invalid".to_owned()],
    );
    let recovery = owner::generate_recovery_key()?;
    let genesis = owner::genesis(
        &root,
        &recovery.public_key(),
        &key.public_key(),
        DescriptorContent::new("Bench"),
        &host,
        now,
    )?;
    let c = genesis.community_id();
    let body = owner::create_body(&genesis, &key, challenge, "owner", now)?;
    let rid = send(sim, o, |s, now| s.send(&body, Some(c), None, now))?;
    let created = sim
        .response(o, rid)?
        .decode::<community::Create>()
        .map_err(|e| format!("community.create: {e:?}"))?;
    sim.community = Some(c);
    sim.general = created.cursors.channels.first().map(|ch| ch.channel_id);
    let body = invite::Create {
        channel_id: None,
        max_uses: 0,
        expires_in_s: None,
        default_role_ids: None,
        requires_approval: None,
        pre_approved: None,
        sponsored: None,
        admission_overrides: None,
    };
    let rid = send(sim, o, |s, now| s.send(&body, Some(c), None, now))?;
    let link = sim
        .response(o, rid)?
        .decode::<invite::Create>()
        .map_err(|e| format!("invite.create: {e:?}"))?
        .link;
    sim.disconnect(o);
    Ok(InvitePayload::parse(link.expose())?)
}

/// Longest refusal wait (ms) that is taken as the pace of a per-minute limit; longer waits
/// (the hourly admission quota) are waited out once.
const PACE_MAX_MS: u64 = 10_000;

/// Admits `n` members one after another: connect, hello, sign a registration, redeem; each
/// goes offline (keeping binding and cursors) once admitted. The host's admission limits
/// (§12) are honoured in simulated time: a refused join waits until the advertised retry time
/// and tries again with a fresh hello, and short waits become the pace of later joins.
/// Returns the number of refused attempts.
///
/// # Errors
/// Any protocol or engine failure.
pub fn admit(sim: &mut Sim, invite: &InvitePayload, n: usize) -> Result<u64> {
    let c = invite.community_id;
    let (mut pace, mut refused) = (0, 0);
    for k in 1..=n {
        let i = sim.add_node(format!("m{k}"));
        loop {
            if pace > 0 {
                sim.clock.advance(pace);
                sim.tick();
            }
            let challenge = sim.connect(i, invite.session_config())?;
            let key = member::generate_member_key()?;
            let name = format!("member {k}");
            let body = member::redeem_body(invite, &key, challenge, name, sim.now())?;
            let rid = send(sim, i, |s, now| s.send(&body, Some(c), None, now))?;
            if let Some(at) = sim.nodes[i].retry_at.take() {
                refused += 1;
                sim.disconnect(i);
                let wait = at.saturating_sub(sim.now()).max(1);
                if wait <= PACE_MAX_MS {
                    pace = pace.max(wait);
                }
                sim.clock.advance(wait);
                sim.tick();
                continue;
            }
            sim.response(i, rid)?;
            sim.disconnect(i);
            break;
        }
    }
    Ok(refused)
}

/// Calls `f` on node `i`'s session, then routes until quiet; returns its request id.
///
/// # Errors
/// When the node is offline or `f` fails.
pub fn send<T>(
    sim: &mut Sim,
    i: usize,
    f: impl FnOnce(
        &mut zaun_community_protocol::client::Session,
        u64,
    ) -> std::result::Result<T, zaun_community_protocol::client::ClientError>,
) -> Result<T> {
    let now = sim.now();
    let session = sim.nodes[i]
        .session
        .as_mut()
        .ok_or_else(|| format!("node {i} is offline"))?;
    let out = f(session, now)?;
    sim.mark(i);
    sim.pump();
    Ok(out)
}
