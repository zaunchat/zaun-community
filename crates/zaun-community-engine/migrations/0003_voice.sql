-- Voice channels (specification §8.12). Participants exist only while connected: the engine
-- empties `voice_participants` when it opens, so a restart ends every stay. Server mute and
-- deafen are moderation state and outlive stays, until the member's row goes.
--
-- `key_package` is the member's opaque media key package for this stay (at most 6 KiB); the
-- host relays it and never reads it. Media never passes through the host.

CREATE TABLE voice_participants (
    community_id  BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    member_id     BLOB NOT NULL CHECK (length(member_id) = 16),
    channel_id    BLOB NOT NULL CHECK (length(channel_id) = 16),
    conn_id       INTEGER NOT NULL,              -- connections.conn_id of the joining connection
    voice_session BLOB NOT NULL CHECK (length(voice_session) = 16),
    key_package   BLOB NOT NULL CHECK (length(key_package) BETWEEN 1 AND 6144),
    self_mute     INTEGER NOT NULL CHECK (self_mute IN (0, 1)),
    self_deaf     INTEGER NOT NULL CHECK (self_deaf IN (0, 1)),
    can_speak     INTEGER NOT NULL CHECK (can_speak IN (0, 1)),  -- the value last announced
    joined_at     INTEGER NOT NULL,
    PRIMARY KEY (community_id, member_id)
) STRICT;
CREATE INDEX voice_participants_by_channel
    ON voice_participants (community_id, channel_id, joined_at);

CREATE TABLE voice_moderation (
    community_id BLOB NOT NULL,
    member_id    BLOB NOT NULL,
    server_mute  INTEGER NOT NULL CHECK (server_mute IN (0, 1)),
    server_deaf  INTEGER NOT NULL CHECK (server_deaf IN (0, 1)),
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, member_id),
    FOREIGN KEY (community_id, member_id)
        REFERENCES members (community_id, member_id) ON DELETE CASCADE
) STRICT;
