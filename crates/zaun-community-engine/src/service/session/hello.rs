//! `session.hello` / `session.welcome` (specification §6.2).

use zaun_community_protocol::command::object::Binding;
use zaun_community_protocol::command::session::{Hello, HostAttachments, HostVoice, Welcome};
use zaun_community_protocol::envelope::{VersionRange, negotiate};
use zaun_community_protocol::ids::Challenge;
use zaun_community_protocol::signed::{HostSessionProof, SignedObject};

use crate::prelude::*;
use crate::repo::{communities, connections, delivery};
use crate::service::HelloProof;
use crate::service::common::{defaults, views};

/// Negotiates the version, issues a fresh challenge and proves the host key over the client's
/// nonce. A retry of the same hello (same `request_id` and body) keeps the challenge it was
/// given, so a registration signed over the first welcome stays valid whichever welcome
/// reaches the client first. A bound connection keeps its binding: the welcome names it and
/// its community's descriptor and delegation (binding resumption, §6.3). Every hello marks
/// the connection seen (`connections.last_seen_at`), which `migration.reauth` reads to tell
/// a binding still in use from a stale one (§8.9).
///
/// # Errors
/// `UNSUPPORTED_VERSION` (the connection stays unnegotiated), `INTERNAL`.
pub fn hello(ctx: &mut Ctx<'_>, body: &Hello) -> Handled {
    let client = VersionRange {
        min: body.versions.min,
        max: body.versions.max,
    };
    let version = negotiate(client, VersionRange::CURRENT)?;
    let (challenge, signed) = match &ctx.session.retried_hello {
        Some((c, proof)) => (*c, proof.clone()),
        None => (ctx.new_id(Challenge::random)?, None),
    };
    // SPEC: a bound connection's hello may name another community; the binding wins, since
    // a later hello "does not change the binding" (§6.2).
    let target = ctx.session.binding.map(|(c, _)| c).or(body.community_id);
    let hosted = match target {
        Some(c) => communities::get(ctx.tx, c)?
            .filter(|r| r.operating(ctx.now_ms))
            .map(|r| (c, r)),
        None => None,
    };
    let community_id = hosted.as_ref().map(|(c, _)| *c);
    let delegation_epoch = hosted.as_ref().map(|(_, r)| r.delegation_epoch);
    // A resend of the same hello (same nonce, same challenge) gets the proof its first send
    // was given while that names the same community and epoch: signing costs far more than
    // anything else a connection can ask for before it binds (§6.2).
    let proof = match signed
        .filter(|p| p.community_id == community_id && p.delegation_epoch == delegation_epoch)
    {
        Some(p) => p.proof,
        None => HostSessionProof {
            host_id: ctx.host.id,
            client_nonce: body.client_nonce,
            host_challenge: challenge,
            community_id,
            delegation_epoch,
            issued_at: ctx.now_ms,
        }
        .sign(&ctx.host.key)?
        .to_json(),
    };
    let capabilities: Vec<String> = body
        .capabilities
        .iter()
        .filter(|c| {
            defaults::CAPABILITIES.contains(&c.as_str())
                || (c.as_str() == "voice" && ctx.host.voice.is_some())
        })
        .cloned()
        .collect();
    let prompt_acks = capabilities.iter().any(|c| c == defaults::ACK_PROMPT);
    let push_hold = capabilities.iter().any(|c| c == defaults::PUSH_HOLD);
    let activity_counts = capabilities.iter().any(|c| c == defaults::ACTIVITY_COUNTS);
    // §6.2: the client holds the pair the welcome gives, or the one its hello names when that
    // is the current one, which the welcome then leaves out. Later responses leave it out too.
    let held = hosted.as_ref().map(|(_, r)| views::descriptor_hash(r));
    let left_out = held.is_some() && held == body.held_descriptor;
    let pair = hosted
        .as_ref()
        .filter(|_| !left_out)
        .map(|(_, r)| views::signed_pair(r));
    let welcome = Welcome {
        version,
        host_public_key: ctx.host.public.clone(),
        host_id: ctx.host.id,
        host_challenge: challenge,
        incarnation: ctx.host.incarnation,
        proof: proof.clone(),
        capabilities,
        limits: rate_limits(ctx),
        binding: ctx
            .session
            .binding
            .map(|(community_id, member_id)| Binding {
                community_id,
                member_id,
            }),
        descriptor: pair.as_ref().map(|(d, _)| d.clone()),
        delegation: pair.map(|(_, g)| g),
        attachments: ctx.host.attachments.map(|a| HostAttachments {
            max_bytes: a.max_bytes,
            file_servers: ctx.host.file_servers.clone(),
            relay_ttl_s: a.relay_ttl_ms / 1000,
            keep: a.keep,
        }),
        voice: ctx.host.voice.as_ref().map(|v| HostVoice {
            mesh_max: v.mesh_max,
            ice_policy: v.policy(),
        }),
        expressions: ctx.host.expressions.map(|e| {
            zaun_community_protocol::command::session::HostExpressions {
                max_emojis: e.max_emojis,
                max_stickers: e.max_stickers,
                max_bytes: e.max_bytes,
            }
        }),
    };
    // A hello on a bound connection starts the member's new session: `none` channels show
    // only what is posted from now on (§10.6).
    if let Some((c, m)) = ctx.session.binding {
        delivery::start_none_sessions(ctx.tx, c, m)?;
    }
    connections::touch(ctx.tx, ctx.session.conn_id, ctx.now_ms)?;
    ctx.changes.hello = Some((version, challenge));
    ctx.changes.prompt_acks = prompt_acks;
    ctx.changes.push_hold = push_hold;
    ctx.changes.activity_counts = activity_counts;
    ctx.changes.hello_proof = Some(HelloProof {
        community_id,
        delegation_epoch,
        proof,
    });
    ctx.changes.held_pair = held;
    ok(&welcome)
}

/// The effective limits (§6.2) with `rate`: the member-scope budgets a client may pace itself
/// by, and `scale_pct`, the bound member's share of the content ones (§12).
fn rate_limits(ctx: &Ctx<'_>) -> serde_json::Map<String, serde_json::Value> {
    use crate::service::ratelimit::standing::MODERATION_BITS;
    use crate::service::ratelimit::trust::Tier;
    let mut limits = defaults::limits(ctx.host.window);
    let hints = ctx.host.rate.borrow();
    let mut rate = hints.map.clone();
    let pct = ctx.actor.as_ref().map_or(100, |a| {
        let cp = a.resolver(ctx.now_ms).community().effective;
        let moderator = a.is_owner || cp.intersects(MODERATION_BITS);
        Tier::of(a, moderator, &hints.abuse, ctx.now_ms).pct(&hints.abuse, false)
    });
    rate.insert("scale_pct".into(), pct.into());
    limits.insert("rate".into(), rate.into());
    limits
}
