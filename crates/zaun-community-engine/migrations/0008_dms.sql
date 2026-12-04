-- Direct messages between a bot and a member (specification §8.15).

-- A DM is a `channels` row (kind 'text' in storage; `dm` on the wire) marked here with its two
-- participants: `bot_member` (the bot) and `member_id` (the person). Only they ever see it.
CREATE TABLE dm_channels (
    community_id  BLOB NOT NULL,
    channel_id    BLOB NOT NULL,
    bot_member    BLOB NOT NULL,
    member_id     BLOB NOT NULL,
    opened_by     BLOB NOT NULL,
    created_at    INTEGER NOT NULL,
    bot_closed    INTEGER NOT NULL DEFAULT 0 CHECK (bot_closed IN (0, 1)),
    member_closed INTEGER NOT NULL DEFAULT 0 CHECK (member_closed IN (0, 1)),
    member_spoke  INTEGER NOT NULL DEFAULT 0 CHECK (member_spoke IN (0, 1)), -- the member wrote in it
    PRIMARY KEY (community_id, channel_id),
    UNIQUE (community_id, bot_member, member_id),
    CHECK (bot_member != member_id),
    FOREIGN KEY (community_id, channel_id) REFERENCES channels (community_id, channel_id) ON DELETE CASCADE,
    FOREIGN KEY (community_id, bot_member) REFERENCES members (community_id, member_id),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id)
) STRICT;
CREATE INDEX dm_channels_by_member ON dm_channels (community_id, member_id);
CREATE INDEX dm_channels_by_opener ON dm_channels (community_id, bot_member, created_at);

-- A member's own settings (`member.settings.*`); no row means the defaults.
CREATE TABLE member_settings (
    community_id  BLOB NOT NULL,
    member_id     BLOB NOT NULL,
    dms_from_bots INTEGER NOT NULL DEFAULT 1 CHECK (dms_from_bots IN (0, 1)),
    PRIMARY KEY (community_id, member_id),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id) ON DELETE CASCADE
) STRICT;
