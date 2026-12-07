//! Bots made directly in `host.db`, independent of the `bot.*` handlers.

use zaun_community_protocol::ids::{BotId, CommunityId, MemberId};

use super::Net;

/// Marks `member` of `community` an enabled external bot (`members.bot_id` and a `bots` row);
/// returns its bot id.
pub fn mark_external_bot(net: &Net, community: CommunityId, member: MemberId) -> BotId {
    let bot_id = BotId::random().unwrap();
    let db = rusqlite::Connection::open(&net.path).unwrap();
    let (c, m) = (community.as_bytes(), member.as_bytes());
    db.execute(
        "UPDATE members SET bot_id = ?3 WHERE community_id = ?1 AND member_id = ?2",
        rusqlite::params![c, m, bot_id.as_bytes()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO bots (community_id, bot_id, member_id, kind, app_id, name, version, signed, \
         grants, state, installed_at, updated_at, granted_at) VALUES \
         (?1, ?2, ?3, 'external', 'org.example.test', 'Test', '', 0, \
         '{\"permissions\":\"0\",\"capabilities\":{}}', 'enabled', 0, 0, 0)",
        rusqlite::params![c, bot_id.as_bytes(), m],
    )
    .unwrap();
    bot_id
}
