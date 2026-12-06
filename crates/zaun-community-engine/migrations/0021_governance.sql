-- Governance fixes (permissions §4.3, specification §8.3, §8.9).

-- S4: the banning actor's top role position at ban time. `member.unban` needs a top position
-- strictly above it. NULL is the owner (+∞): only the owner lifts the owner's bans.
ALTER TABLE bans ADD COLUMN actor_position INTEGER CHECK (actor_position IS NULL OR actor_position >= 0);

-- Existing bans take the actor's current top position (0 with no role), NULL when the actor is
-- the community's owner.
UPDATE bans SET actor_position = CASE
    WHEN actor_member_id = (SELECT owner_member_id FROM communities c
                            WHERE c.community_id = bans.community_id) THEN NULL
    ELSE coalesce((SELECT max(r.position) FROM member_roles mr
                   JOIN roles r ON r.community_id = mr.community_id AND r.role_id = mr.role_id
                   WHERE mr.community_id = bans.community_id
                   AND mr.member_id = bans.actor_member_id), 0)
END;

-- S9: until when (ms) a rejected member key may not request membership or redeem an
-- invitation here. Kept on the `left` row the rejection leaves (never deleted); a past value
-- means nothing.
ALTER TABLE members ADD COLUMN rejected_until INTEGER;

-- S11: `member.list` with `order: "joined"` pages by join time (a pending member's request
-- time), then member id.
CREATE INDEX members_by_join ON members (community_id, coalesce(joined_at, requested_at), member_id);
