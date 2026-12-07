-- Relay-only attachments (specification §8.5, ADR-0014 item 4 as revised): by default a
-- member puts the file on the XFTP servers and the host keeps only the upload's sender
-- description, never the bytes, until the servers drop the file. `KEEP_FILES` keeps a file
-- for good: the host stores its bytes, as every attachment before this migration.
--
-- `state` gains `relay` (the host holds the sealed sender description) and `expired` (its
-- `expires_at` passed and the description is gone). Kept is `receiving` or `stored`, so the
-- keep flag is the state: every row of an older host stays what it was, kept.
--
-- `relay_sender_sealed` is the sender description sealed with XChaCha20-Poly1305 under the
-- host secret (db/secrets, as bot secrets), bound to ('attachment_sender', community,
-- attachment). `relay_sender` holds it in the clear only between an import and the seal
-- that follows it. `width`, `height`, `duration_ms` and `preview` are media hints the uploader
-- set, never checked against the bytes. `accepted` on a `relay` row means the host is fetching it to keep it, for
-- `keeper_id`. A deleted relay row hands its sealed description to `attachment_trash`, so the
-- host can still take the upload off the servers.
--
-- The CHECKs on `state` change, so the table is rebuilt; no row is deleted (a DROP TABLE's
-- implicit delete fires no trigger), and the trash stays as it was.

DROP TRIGGER messages_tombstone_attachments;
DROP TRIGGER attachments_trash;

CREATE TABLE attachments_next (
    community_id  BLOB NOT NULL,
    attachment_id BLOB NOT NULL CHECK (length(attachment_id) = 16),
    channel_id    BLOB NOT NULL,
    uploader_id   BLOB NOT NULL,
    message_id    BLOB,                          -- NULL until message.send attaches it
    position      INTEGER,                       -- its place in the message's list
    file_name     TEXT NOT NULL CHECK (length(file_name) BETWEEN 1 AND 1020),
    media_type    TEXT NOT NULL CHECK (length(media_type) BETWEEN 3 AND 127),
    size          INTEGER NOT NULL CHECK (size > 0),
    sha3_256      BLOB NOT NULL CHECK (length(sha3_256) = 32),
    state         TEXT NOT NULL CHECK (state IN ('receiving', 'stored', 'relay', 'expired')),
    accepted      INTEGER NOT NULL DEFAULT 0 CHECK (accepted IN (0, 1)), -- the host is receiving it
    deadline_at   INTEGER,                       -- receiving: give up; unattached: remove
    created_at    INTEGER NOT NULL,
    expires_at    INTEGER,                       -- relay: the host stops serving it; expired: it did
    relay_sender  TEXT CHECK (relay_sender IS NULL OR length(relay_sender) BETWEEN 1 AND 49152),
    relay_sender_sealed BLOB CHECK (relay_sender_sealed IS NULL OR length(relay_sender_sealed) BETWEEN 42 AND 49193),
    keeper_id     BLOB,                          -- relay being kept: who asked
    -- Media hints the uploader set (bounds checked only): a picture or video's size, its
    -- length, a ThumbHash preview.
    width         INTEGER CHECK (width IS NULL OR width BETWEEN 1 AND 16384),
    height        INTEGER CHECK (height IS NULL OR height BETWEEN 1 AND 16384),
    duration_ms   INTEGER CHECK (duration_ms IS NULL OR duration_ms BETWEEN 0 AND 4294967295),
    preview       BLOB CHECK (preview IS NULL OR length(preview) BETWEEN 1 AND 64),
    PRIMARY KEY (community_id, attachment_id),
    CHECK ((message_id IS NULL) = (position IS NULL)),
    CHECK (message_id IS NULL OR state <> 'receiving'),
    CHECK ((deadline_at IS NULL) = (message_id IS NOT NULL)),
    CHECK ((expires_at IS NOT NULL) = (state IN ('relay', 'expired'))),
    CHECK ((state = 'relay') = (relay_sender IS NOT NULL OR relay_sender_sealed IS NOT NULL)),
    CHECK (relay_sender IS NULL OR relay_sender_sealed IS NULL),
    CHECK (keeper_id IS NULL OR (state = 'relay' AND accepted = 1)),
    FOREIGN KEY (community_id, channel_id) REFERENCES channels (community_id, channel_id) ON DELETE CASCADE,
    FOREIGN KEY (community_id, message_id) REFERENCES messages (community_id, message_id) ON DELETE CASCADE,
    FOREIGN KEY (community_id, uploader_id) REFERENCES members (community_id, member_id) ON DELETE CASCADE
) STRICT;

INSERT INTO attachments_next (community_id, attachment_id, channel_id, uploader_id, message_id,
        position, file_name, media_type, size, sha3_256, state, accepted, deadline_at, created_at)
    SELECT community_id, attachment_id, channel_id, uploader_id, message_id, position, file_name,
        media_type, size, sha3_256, state, accepted, deadline_at, created_at
    FROM attachments;

DROP TABLE attachments;
ALTER TABLE attachments_next RENAME TO attachments;

CREATE INDEX attachments_by_message ON attachments (community_id, message_id, position)
    WHERE message_id IS NOT NULL;
CREATE INDEX attachments_deadline ON attachments (deadline_at) WHERE deadline_at IS NOT NULL;
CREATE INDEX attachments_by_uploader ON attachments (community_id, uploader_id);
CREATE INDEX attachments_by_channel ON attachments (community_id, channel_id);
CREATE INDEX attachments_relay_expiry ON attachments (expires_at) WHERE state = 'relay';

-- A deleted relay row's sealed sender description, size and end, so the host can still take
-- the upload off the servers.
ALTER TABLE attachment_trash ADD COLUMN relay_sender_sealed BLOB;
ALTER TABLE attachment_trash ADD COLUMN relay_size INTEGER;
ALTER TABLE attachment_trash ADD COLUMN relay_expires_at INTEGER;

CREATE TRIGGER attachments_trash AFTER DELETE ON attachments
BEGIN
    INSERT OR IGNORE INTO attachment_trash (community_id, attachment_id, relay_sender_sealed,
            relay_size, relay_expires_at)
        VALUES (OLD.community_id, OLD.attachment_id, OLD.relay_sender_sealed,
            CASE WHEN OLD.relay_sender_sealed IS NULL THEN NULL ELSE OLD.size END,
            CASE WHEN OLD.relay_sender_sealed IS NULL THEN NULL ELSE OLD.expires_at END);
END;

-- A deleted message (a tombstone) loses its attachments.
CREATE TRIGGER messages_tombstone_attachments AFTER UPDATE OF content ON messages
    WHEN NEW.content IS NULL AND OLD.content IS NOT NULL
BEGIN
    DELETE FROM attachments
        WHERE community_id = NEW.community_id AND message_id = NEW.message_id;
END;
