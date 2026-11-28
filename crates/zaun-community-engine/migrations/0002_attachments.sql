-- Attachments (specification §8.5, ADR-0014). Replaces the placeholder table of 0001, which
-- no host ever wrote to.
--
-- A row is an upload in progress (`receiving`) or a file the host holds (`stored`). An
-- upload is first on no message (`message_id` NULL) and is attached by `message.send`.
-- Deleting a row, by any path (expiry, message tombstone, channel delete, cascade), queues its
-- file in `attachment_trash`; the engine hands the queue to the host, which removes the bytes.
-- The file of attachment A of community C is `<C b64>/<A b64>` under the host's attachment
-- folder: never a name a member chose.

DROP INDEX attachments_xftp_expiry;
DROP INDEX attachments_by_message;
DROP TABLE attachments;

CREATE TABLE attachments (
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
    state         TEXT NOT NULL CHECK (state IN ('receiving', 'stored')),
    accepted      INTEGER NOT NULL DEFAULT 0 CHECK (accepted IN (0, 1)), -- the host is receiving it
    deadline_at   INTEGER,                       -- receiving: give up; stored and unattached: remove
    created_at    INTEGER NOT NULL,
    PRIMARY KEY (community_id, attachment_id),
    CHECK ((message_id IS NULL) = (position IS NULL)),
    CHECK (message_id IS NULL OR state = 'stored'),
    CHECK ((deadline_at IS NULL) = (message_id IS NOT NULL)),
    FOREIGN KEY (community_id, channel_id) REFERENCES channels (community_id, channel_id) ON DELETE CASCADE,
    FOREIGN KEY (community_id, message_id) REFERENCES messages (community_id, message_id) ON DELETE CASCADE,
    FOREIGN KEY (community_id, uploader_id) REFERENCES members (community_id, member_id) ON DELETE CASCADE
) STRICT;
CREATE INDEX attachments_by_message ON attachments (community_id, message_id, position)
    WHERE message_id IS NOT NULL;
CREATE INDEX attachments_deadline ON attachments (deadline_at) WHERE deadline_at IS NOT NULL;

-- Files whose row is gone and whose bytes the host still has to remove.
CREATE TABLE attachment_trash (
    community_id  BLOB NOT NULL,
    attachment_id BLOB NOT NULL,
    PRIMARY KEY (community_id, attachment_id)
) STRICT;

CREATE TRIGGER attachments_trash AFTER DELETE ON attachments
BEGIN
    INSERT OR IGNORE INTO attachment_trash (community_id, attachment_id)
        VALUES (OLD.community_id, OLD.attachment_id);
END;

-- A deleted message (a tombstone) loses its attachments.
CREATE TRIGGER messages_tombstone_attachments AFTER UPDATE OF content ON messages
    WHEN NEW.content IS NULL AND OLD.content IS NOT NULL
BEGIN
    DELETE FROM attachments
        WHERE community_id = NEW.community_id AND message_id = NEW.message_id;
END;

-- Downloads the host is sending now (the transfer slots; cleared when the engine opens).
CREATE TABLE attachment_sends (
    community_id  BLOB NOT NULL,
    attachment_id BLOB NOT NULL,
    conn_ref      TEXT NOT NULL,
    member_id     BLOB NOT NULL,
    started_at    INTEGER NOT NULL,
    PRIMARY KEY (community_id, attachment_id, conn_ref)
) STRICT;
