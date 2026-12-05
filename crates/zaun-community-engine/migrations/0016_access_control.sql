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

-- Admission overrides (specification §8.6, permissions §4.7): the stricter values the
-- invitation a member redeemed set, kept with the member so they bind it even after the
-- invitation is revoked or purged. NULL = the community policy's. The effective value is the
-- stricter of this and the current policy (the longer period, the higher minimum, the union
-- of the masks), so a policy update still applies to current members (§8.9).
ALTER TABLE members ADD COLUMN admission_waiting_s INTEGER
    CHECK (admission_waiting_s IS NULL OR admission_waiting_s >= 0);
ALTER TABLE members ADD COLUMN admission_probation_s INTEGER
    CHECK (admission_probation_s IS NULL OR admission_probation_s >= 0);
ALTER TABLE members ADD COLUMN admission_activity_min INTEGER
    CHECK (admission_activity_min IS NULL OR admission_activity_min >= 0);
ALTER TABLE members ADD COLUMN admission_newcomer INTEGER;

-- Backfill from the invitation each member redeemed, while it still exists.
UPDATE members SET
    admission_waiting_s = (SELECT json_extract(i.admission_overrides, '$.waiting_period_s')
        FROM invites AS i WHERE i.community_id = members.community_id
        AND i.invite_id = members.invited_by_invite),
    admission_probation_s = (SELECT json_extract(i.admission_overrides, '$.probation_period_s')
        FROM invites AS i WHERE i.community_id = members.community_id
        AND i.invite_id = members.invited_by_invite),
    admission_activity_min = (SELECT
        json_extract(i.admission_overrides, '$.probation_activity_min')
        FROM invites AS i WHERE i.community_id = members.community_id
        AND i.invite_id = members.invited_by_invite),
    admission_newcomer = (SELECT CAST(json_extract(i.admission_overrides,
        '$.newcomer_restrictions') AS INTEGER)
        FROM invites AS i WHERE i.community_id = members.community_id
        AND i.invite_id = members.invited_by_invite)
WHERE invited_by_invite IS NOT NULL AND state != 'left';

-- A member still in probation keeps it until its invitation's longer period ends.
UPDATE members SET probation_until = max(probation_until,
    coalesce(approved_at, joined_at) + admission_probation_s * 1000)
WHERE state = 'probation' AND admission_probation_s IS NOT NULL;
