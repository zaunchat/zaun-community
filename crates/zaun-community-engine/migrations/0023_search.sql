-- Message search (specification §8.5 `message.search`): a full-text index over the content of
-- live messages, kept by triggers so that no path that edits or deletes a message can skip it.
--
-- `message_search` gives every live message (content NOT NULL) a stable `doc`: its acceptance
-- time in the high bits and a tie-break below (`created_at · 2^20 + n`), so the index's rowid
-- order is time order whatever order rows arrive in (this migration's backfill, an import),
-- and `VACUUM` never renumbers it (an INTEGER PRIMARY KEY; `messages` has only an implicit
-- rowid). A row goes when its message is deleted or becomes a tombstone.
CREATE TABLE message_search (
    doc          INTEGER PRIMARY KEY,
    community_id BLOB NOT NULL,
    message_id   BLOB NOT NULL,
    UNIQUE (community_id, message_id),
    FOREIGN KEY (community_id, message_id) REFERENCES messages (community_id, message_id)
) STRICT;
-- A community's messages in time order, for searches with filters but no words.
CREATE INDEX message_search_by_doc ON message_search (community_id, doc);

-- The index itself. Contentless (`content=''`): it keeps no copy of the text. A row leaves it
-- through the FTS5 `delete` command with the exact indexed text, which the triggers take from
-- OLD.content. `secure-delete` removes a deleted row's terms from the index pages at once
-- (rather than adding delete markers that keep them until a merge) and removes a term that no
-- row uses any more; the connection's `secure_delete` pragma zeroes the freed cells, and the
-- retention pass's checkpoint empties the WAL. So no deleted or edited-away word stays on disk.
CREATE VIRTUAL TABLE message_fts USING fts5(
    body,
    content = '',
    tokenize = 'unicode61 remove_diacritics 2'
);
INSERT INTO message_fts (message_fts, rank) VALUES ('secure-delete', 1);

CREATE TRIGGER messages_search_insert AFTER INSERT ON messages
    WHEN NEW.content IS NOT NULL
BEGIN
    INSERT INTO message_search (doc, community_id, message_id) VALUES (
        coalesce(
            (SELECT max(doc) + 1 FROM message_search
                WHERE doc >= NEW.created_at * 1048576 AND doc < (NEW.created_at + 1) * 1048576),
            NEW.created_at * 1048576),
        NEW.community_id, NEW.message_id);
    INSERT INTO message_fts (rowid, body)
        SELECT doc, NEW.content FROM message_search
        WHERE community_id = NEW.community_id AND message_id = NEW.message_id;
END;

-- An edit replaces the indexed text; a tombstone (content NULL) removes the message.
CREATE TRIGGER messages_search_update AFTER UPDATE OF content ON messages
BEGIN
    INSERT INTO message_fts (message_fts, rowid, body)
        SELECT 'delete', doc, OLD.content FROM message_search
        WHERE community_id = OLD.community_id AND message_id = OLD.message_id;
    DELETE FROM message_search
        WHERE community_id = OLD.community_id AND message_id = OLD.message_id
          AND NEW.content IS NULL;
    INSERT INTO message_fts (rowid, body)
        SELECT doc, NEW.content FROM message_search
        WHERE community_id = NEW.community_id AND message_id = NEW.message_id;
END;

-- Retention, a channel's or a community's deletion (cascades fire this too).
CREATE TRIGGER messages_search_delete AFTER DELETE ON messages
BEGIN
    INSERT INTO message_fts (message_fts, rowid, body)
        SELECT 'delete', doc, OLD.content FROM message_search
        WHERE community_id = OLD.community_id AND message_id = OLD.message_id;
    DELETE FROM message_search
        WHERE community_id = OLD.community_id AND message_id = OLD.message_id;
END;

-- The live messages already stored get their docs here; their text is indexed in batches by
-- the backfill that follows this migration (`db/backfill.rs`).
INSERT INTO message_search (doc, community_id, message_id)
    SELECT created_at * 1048576
           + row_number() OVER (PARTITION BY created_at ORDER BY created_seq, rowid) - 1,
           community_id, message_id
    FROM messages WHERE content IS NOT NULL;
