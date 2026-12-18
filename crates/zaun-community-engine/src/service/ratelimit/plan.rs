//! What a command costs (specification §11 categories, §12 layering): the member or
//! connection scope plus the invitation, channel, community and host aggregates.

use zaun_community_protocol::command::member::{AvatarUpload, BannerUpload};
use zaun_community_protocol::command::{Body, Command as C, sync};
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::envelope::RateCategory as K;
use zaun_community_protocol::ids::InviteSecret;

use crate::prelude::*;
use crate::service::ratelimit::bill::Bill;
use crate::service::ratelimit::limiter::{Charge, Who};
use crate::service::ratelimit::standing::{Standing, is_moderation};
use crate::service::ratelimit::weigh;

/// Who sent a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sender {
    /// The connection.
    pub conn: i64,
    /// The binding, if any.
    pub member: Option<(CommunityId, MemberId)>,
    /// A hosted bot's connection (`bot:`).
    pub bot: bool,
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
/// connection's `sync.ack` is charged like any other command. A bot's other commands also
/// cost its own hourly budget and the bots' share of the host (`Who::Bot`, `Who::Bots`).
#[must_use]
pub fn commands(s: Sender, kind: &str) -> Vec<Charge> {
    let standing = Standing {
        bot: s.bot.then_some(100),
        ..Standing::default()
    };
    let mut bill = Bill::new(standing);
    bill.add(s.who(), K::Commands, 1);
    if !(kind == sync::Ack::NAME && s.member.is_some()) {
        bill.add(Who::Host, K::Commands, 1);
        bill.bot(s.who(), false, K::Commands, 1);
    }
    bill.0
}

/// Bytes of one upload-budget token.
const MIB: u64 = 1 << 20;

/// The category charges of a parsed command. `community` and `channel` are the target
/// (binding or envelope) and the channel (envelope or body); `standing` is the sender's.
#[must_use]
pub fn charges(
    cmd: &C,
    s: Sender,
    standing: Standing,
    community: Option<CommunityId>,
    channel: Option<ChannelId>,
) -> Vec<Charge> {
    let mut bill = Bill::new(standing);
    let me = s.who();
    if is_moderation(cmd, standing) {
        bill.moderation(me);
        return bill.0;
    }
    match cmd {
        // Encrypted channels (§8.18): key packages, group fetches and commits take the
        // message budget; a commit reaches every reader of the channel as a message does.
        C::E2eeKeyPackagesPublish(_)
        | C::E2eeGroupCreate(_)
        | C::E2eeGroupGet(_)
        | C::E2eeRosterGet(_)
        | C::E2eeCommit(_) => {
            bill.messages(me, community, channel, 1);
        }
        // A message weighs more with many links (`weigh.rs`); its mentions cost by reach.
        C::MessageSend(b) => {
            let weight = weigh::message(Some(&b.content));
            bill.messages(me, community, channel, weight);
            bill.bot(me, false, K::Messages, weight);
            bill.add(me, K::Mentions, weigh::mentions(b.mentions.as_ref()));
        }
        // An edit or a deletion reaches every reader as a new message does, so it takes the
        // same budget; an edit's new mentions notify like a new message's.
        C::MessageEdit(b) => {
            let weight = weigh::message(Some(&b.content));
            bill.messages(me, community, channel, weight);
            bill.bot(me, true, K::Messages, weight);
            bill.add(me, K::Mentions, weigh::mentions(b.mentions.as_ref()));
        }
        // A bot's deletions, pins and clears come out of its own message budget too.
        C::MessageDelete(_) | C::MessagePin(_) | C::MessageUnpin(_) | C::ReactionClear(_) => {
            bill.messages(me, community, channel, 1);
            bill.bot(me, false, K::Messages, 1);
        }
        // A pin (above) reaches every reader (`channel.pins_updated`, and its "pinned a
        // message"), as a message does; unpinning likewise. Listing pins is a history read.
        // Clearing reactions (above) reaches every reader as a deletion does; reading one
        // message or who reacted is a history read.
        C::ChannelPins(_) | C::MessageGet(_) | C::ReactionList(_) => {
            bill.add(me, K::History, 1);
            bill.aggregate(community, K::History);
        }
        C::ReactionAdd(_) | C::ReactionRemove(_) => {
            bill.add(me, K::Reactions, 1);
            bill.bot(me, false, K::Reactions, 1);
            bill.channel((community, channel), K::Reactions);
            bill.aggregate(community, K::Reactions);
        }
        // An upload also spends its size from the member's and the community's byte budgets.
        C::AttachmentUpload(b) => {
            bill.add(me, K::Attachments, 1);
            bill.aggregate(community, K::Attachments);
            if let Some((c, m)) = s.member {
                let mib = usize::try_from(b.size.div_ceil(MIB)).unwrap_or(usize::MAX);
                bill.add(Who::MemberBytes(c, m), K::Attachments, mib);
                bill.add(Who::CommunityBytes(c), K::Attachments, mib);
            }
        }
        C::AttachmentDownload(_) | C::AttachmentKeep(_) => {
            bill.add(me, K::Attachments, 1);
            bill.aggregate(community, K::Attachments);
        }
        // Each change reaches every member's stream: a manager's churn is paced like uploads.
        // Pieces of an image cost only `commands`; images are read like sync pages. A command
        // permissions change sends the bot's command list to every member again.
        C::ExpressionCreate(_)
        | C::ExpressionUpdate(_)
        | C::ExpressionDelete(_)
        | C::CommandPermissionsUpdate(_) => {
            bill.add(me, K::Attachments, 1);
            bill.aggregate(community, K::Attachments);
        }
        // A new community picture (its first piece) is paced as an expression's image.
        C::CommunityPictureUpload(b) if b.upload.offset == 0 => {
            bill.add(me, K::Attachments, 1);
            bill.aggregate(community, K::Attachments);
        }
        C::ExpressionFetch(_) => {
            bill.add(me, K::Sync, 1);
            bill.aggregate(community, K::Sync);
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
        C::MessageSearch(_) => {
            bill.add(me, K::Search, 1);
            bill.aggregate(community, K::Search);
        }
        // A member-list page is a sync read: a large community is listed as it is shown.
        C::SyncEvents(_) | C::SyncSnapshot(_) | C::SyncResume(_) | C::MemberList(_) => {
            bill.add(me, K::Sync, 1);
            bill.aggregate(community, K::Sync);
        }
        C::InteractionCreate(_) => {
            bill.add(me, K::Interactions, 1);
            bill.aggregate(community, K::Interactions);
        }
        // Every online member is told (`member.updated`, live). Renaming someone else, or
        // resetting their avatar, bio or banner, costs `moderation` instead (above).
        C::MemberStatusSet(_)
        | C::MemberUpdate(_)
        | C::MemberAvatarSet(_)
        | C::MemberProfileSet(_) => {
            bill.add(me, K::Profile, 1);
            bill.aggregate(community, K::Profile);
        }
        // An avatar's pieces cost only `commands`, as an expression's do; starting a new image
        // (offset 0) costs a `profile` token too, so a member cannot churn staged images.
        C::MemberAvatarUpload(AvatarUpload(b)) | C::MemberBannerUpload(BannerUpload(b))
            if b.offset == 0 =>
        {
            bill.add(me, K::Profile, 1);
            bill.aggregate(community, K::Profile);
        }
        // A request a member is asked to answer (§8.15.1); bots' DM opens are counted by
        // `dm.open` itself.
        C::DmRequestSend(_) => {
            bill.add(me, K::Dms, 1);
            bill.aggregate(community, K::Dms);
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
