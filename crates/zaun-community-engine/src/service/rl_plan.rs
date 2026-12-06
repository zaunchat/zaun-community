//! What a command costs (specification §11 categories, §12 layering): the member or
//! connection scope plus the invitation, channel, community and host aggregates.

use zaun_community_protocol::command::Command as C;
use zaun_community_protocol::command::{Body, sync};
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::envelope::RateCategory as K;
use zaun_community_protocol::ids::InviteSecret;
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};

use super::rl_limiter::{Charge, Who};

/// Who sent a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sender {
    /// The connection.
    pub conn: i64,
    /// The binding, if any.
    pub member: Option<(CommunityId, MemberId)>,
}

impl Sender {
    /// The member scope when bound, else the connection scope.
    #[must_use]
    pub fn who(self) -> Who {
        self.member
            .map_or(Who::Connection(self.conn), |(c, m)| Who::Member(c, m))
    }
}

/// The stored hash of an invitation secret (§8.6), the key of its `invite` scope.
#[must_use]
pub fn invite_hash(secret: &InviteSecret) -> [u8; 32] {
    let mut input = b"zaun/invite/v1\0".to_vec();
    input.extend_from_slice(secret.expose());
    content_hash(&input)
}

/// The `commands` charge of an envelope of type `kind` (signals included).
///
/// A bound member's `sync.ack` is charged to its member scope only, not to the host
/// aggregate (§10.5, §12): acks are self-limiting (about one per 8 frames the host itself
/// sent to that member), and refusing one only stalls that member's delivery. An unbound
/// connection's `sync.ack` is charged like any other command.
#[must_use]
pub fn commands(s: Sender, kind: &str) -> Vec<Charge> {
    let mut bill = Bill(Vec::new());
    bill.add(s.who(), K::Commands, 1);
    if !(kind == sync::Ack::NAME && s.member.is_some()) {
        bill.add(Who::Host, K::Commands, 1);
    }
    bill.0
}

struct Bill(Vec<Charge>);

impl Bill {
    fn add(&mut self, who: Who, category: K, n: usize) {
        if n > 0 {
            let n = u32::try_from(n).unwrap_or(u32::MAX);
            self.0.push(Charge { who, category, n });
        }
    }

    /// The community (if known) and host aggregates.
    fn aggregate(&mut self, community: Option<CommunityId>, category: K) {
        if let Some(c) = community {
            self.add(Who::Community(c), category, 1);
        }
        self.add(Who::Host, category, 1);
    }

    /// A message's buckets: the sender, the channel, the community and the host.
    fn messages(&mut self, me: Who, community: Option<CommunityId>, channel: Option<ChannelId>) {
        self.add(me, K::Messages, 1);
        self.channel((community, channel), K::Messages);
        self.aggregate(community, K::Messages);
    }

    fn channel(&mut self, target: (Option<CommunityId>, Option<ChannelId>), category: K) {
        if let (Some(c), Some(ch)) = target {
            self.add(Who::Channel(c, ch), category, 1);
        }
    }
}

/// Mentions a command asks for: each member, each role, and `@everyone`.
fn mention_count(m: Option<&zaun_community_protocol::command::object::Mentions>) -> usize {
    m.map_or(0, |m| {
        m.members.len() + m.roles.len() + usize::from(m.everyone)
    })
}

/// The category charges of a parsed command. `community` and `channel` are the target
/// (binding or envelope) and the channel (envelope or body).
#[must_use]
pub fn charges(
    cmd: &C,
    s: Sender,
    community: Option<CommunityId>,
    channel: Option<ChannelId>,
) -> Vec<Charge> {
    let mut bill = Bill(Vec::new());
    let me = s.who();
    match cmd {
        C::MessageSend(b) => {
            bill.messages(me, community, channel);
            bill.add(me, K::Mentions, mention_count(b.mentions.as_ref()));
        }
        // An edit or a deletion reaches every reader as a new message does, so it takes the
        // same budget; an edit's new mentions notify like a new message's.
        C::MessageEdit(b) => {
            bill.messages(me, community, channel);
            bill.add(me, K::Mentions, mention_count(b.mentions.as_ref()));
        }
        C::MessageDelete(_) => bill.messages(me, community, channel),
        C::ReactionAdd(_) | C::ReactionRemove(_) => {
            bill.add(me, K::Reactions, 1);
            bill.channel((community, channel), K::Reactions);
            bill.aggregate(community, K::Reactions);
        }
        C::AttachmentUpload(_) | C::AttachmentDownload(_) => {
            bill.add(me, K::Attachments, 1);
            bill.aggregate(community, K::Attachments);
        }
        // Joins, signalling and keys of a mesh: about 2 × (participants − 1) signals per
        // joiner plus trickled ICE candidates. Keys fan out to every participant and signals
        // land on one, so each has a budget of its own besides.
        C::VoiceJoin(_)
        | C::VoiceLeave(_)
        | C::VoiceUpdate(_)
        | C::VoiceSignal(_)
        | C::VoiceKeys(_)
        | C::VoiceKeysRequest(_)
        | C::VoiceModerate(_) => {
            bill.add(me, K::Voice, 1);
            bill.aggregate(community, K::Voice);
            match (cmd, s.member) {
                (C::VoiceKeys(_), Some((c, m))) => bill.add(Who::MemberKeys(c, m), K::Voice, 1),
                (C::VoiceSignal(b), Some((c, m))) => {
                    bill.add(Who::MemberTarget(c, m, b.to), K::Voice, 1);
                }
                (C::VoiceKeysRequest(b), Some((c, m))) => {
                    bill.add(Who::MemberKeysRequest(c, m, b.to), K::Voice, 1);
                }
                _ => {}
            }
        }
        C::MessageHistory(_) => {
            bill.add(me, K::History, 1);
            bill.aggregate(community, K::History);
        }
        C::SyncEvents(_) | C::SyncSnapshot(_) | C::SyncResume(_) => {
            bill.add(me, K::Sync, 1);
            bill.aggregate(community, K::Sync);
        }
        C::InteractionCreate(_) => {
            bill.add(me, K::Interactions, 1);
            bill.aggregate(community, K::Interactions);
        }
        // Every online member is told (`member.updated`, live). A moderator renaming someone
        // else is not the member's own budget, only the community's.
        C::MemberStatusSet(_) => {
            bill.add(me, K::Profile, 1);
            bill.aggregate(community, K::Profile);
        }
        C::MemberUpdate(b) => {
            if s.member.is_none_or(|(_, m)| m == b.member_id) {
                bill.add(me, K::Profile, 1);
            }
            bill.aggregate(community, K::Profile);
        }
        // The welcome carries a signed proof (§6.2); unbound hellos also share a host budget.
        C::SessionHello(_) => {
            bill.add(me, K::Hello, 1);
            if s.member.is_none() {
                bill.add(Who::Host, K::Hello, 1);
            }
        }
        C::InviteRedeem(b) => {
            bill.add(me, K::InviteRedeem, 1);
            bill.add(
                Who::Invite(invite_hash(&b.invite_secret)),
                K::InviteRedeem,
                1,
            );
            bill.aggregate(community, K::InviteRedeem);
        }
        C::MembershipRequest(_) => {
            bill.add(me, K::MembershipRequest, 1);
            bill.aggregate(community, K::MembershipRequest);
        }
        // SPEC: §11 has no category for a re-authentication after a move; it costs what an
        // admission request costs a connection and the host, but no community aggregate, so
        // a whole community can follow its move at once.
        C::MigrationReauth(_) => {
            bill.add(me, K::MembershipRequest, 1);
            bill.add(Who::Host, K::MembershipRequest, 1);
        }
        C::CommunityCreate(_) => {
            bill.add(me, K::CommunityCreate, 1);
            bill.add(Who::Host, K::CommunityCreate, 1);
        }
        _ => {}
    }
    bill.0
}
