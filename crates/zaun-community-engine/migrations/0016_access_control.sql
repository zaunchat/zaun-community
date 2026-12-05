-- History access (specification §10.6, ADR-0014). `access_seq` is the channel head when the
-- member last gained access to the channel, raised by every later gain and by each new
-- session in a `none` channel, never lowered. A message stamped `since_joined` or `none` is
-- readable only above it, so a later policy change (to `full`, say) never exposes history
-- posted before the member had access.
ALTER TABLE member_channel_floor
    ADD COLUMN access_seq INTEGER NOT NULL DEFAULT 0 CHECK (access_seq >= 0);

-- Backfill: the head at the member's last gain of access (`set_at`), recovered from the
-- messages accepted by then (two index seeks on messages_by_time; equal times count as
-- before, failing closed), and never below the floor.
UPDATE member_channel_floor SET access_seq = max(floor_seq - 1, coalesce((
    SELECT max(m.created_seq) FROM messages AS m
    WHERE m.community_id = member_channel_floor.community_id
      AND m.channel_id = member_channel_floor.channel_id
      AND m.created_at = (
          SELECT max(n.created_at) FROM messages AS n
          WHERE n.community_id = member_channel_floor.community_id
            AND n.channel_id = member_channel_floor.channel_id
            AND n.created_at <= member_channel_floor.set_at)), 0));

-- The messages of one history policy revision in sequence order: the highest message of a
-- `since_joined` or `none` revision a member had no access to bounds what `sync.events`
-- serves it (service/history_rule.rs). Also indexes the foreign key to
-- channel_history_policies.
CREATE INDEX messages_by_rev ON messages (community_id, channel_id, policy_rev, created_seq);
