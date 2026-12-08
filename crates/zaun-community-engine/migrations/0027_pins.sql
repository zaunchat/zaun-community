-- Pinned messages (specification §8.5 `message.pin`, `message.unpin`, `channel.pins`;
-- permissions §1.1 `PIN_MESSAGES`, bit 29).

-- A channel's pins: at most 250 per channel (checked by the handler). `pinned_at` is distinct
-- within a channel (the handler moves a new pin 1 ms past the newest when they would tie), so
-- it is the `before` cursor of `channel.pins`. A pin goes with its message: by the cascade
-- when the row is deleted (retention, a channel's or community's deletion), by the trigger
-- below when it becomes a tombstone (`message.delete`, a ban's deletion, an interaction's).
CREATE TABLE message_pins (
    community_id BLOB NOT NULL,
    channel_id   BLOB NOT NULL,
    message_id   BLOB NOT NULL,
    pinned_at    INTEGER NOT NULL,
    pinned_by    BLOB NOT NULL CHECK (length(pinned_by) = 16),
    PRIMARY KEY (community_id, message_id),
    UNIQUE (community_id, channel_id, pinned_at),
    FOREIGN KEY (community_id, message_id) REFERENCES messages (community_id, message_id) ON DELETE CASCADE,
    FOREIGN KEY (community_id, pinned_by) REFERENCES members (community_id, member_id)
) STRICT;

CREATE TRIGGER messages_pin_tombstone AFTER UPDATE OF content ON messages
    WHEN NEW.content IS NULL
BEGIN
    DELETE FROM message_pins
        WHERE community_id = OLD.community_id AND message_id = OLD.message_id;
END;

-- System messages (specification §8.5 message `kind`): NULL for an ordinary message, 'pin'
-- for "pinned a message", whose `reference` is the pinned message.
ALTER TABLE messages ADD COLUMN kind TEXT CHECK (kind IS NULL OR kind = 'pin');
ALTER TABLE messages ADD COLUMN reference BLOB
    CHECK (reference IS NULL OR length(reference) = 16);

-- A system message has no text to find: `message.search` never returns one. 0025's insert
-- trigger is replaced to leave them out of the index.
DROP TRIGGER messages_search_insert;
CREATE TRIGGER messages_search_insert AFTER INSERT ON messages
    WHEN NEW.content IS NOT NULL AND NEW.kind IS NULL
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

-- PIN_MESSAGES (bit 29, 536870912) splits pinning off MANAGE_MESSAGES (bit 18, 262144), as
-- Discord did: whoever could pin keeps it. Every role holding MANAGE_MESSAGES gets the bit,
-- and every override that allows or denies MANAGE_MESSAGES allows or denies it too, so a
-- channel that took MANAGE_MESSAGES away still refuses pinning. A bot's managed role keeps
-- exactly its grant (`bot.grant` adds the bit). Newcomer masks that remove MANAGE_MESSAGES
-- remove it too. Bit 29 was unassigned, so no stored value holds it yet.
UPDATE roles SET permissions = permissions | 536870912
    WHERE permissions & 262144 != 0 AND managed_by IS NULL;
UPDATE permission_overwrites SET allow = allow | 536870912
    WHERE allow & 262144 != 0 AND deny & 536870912 = 0;
UPDATE permission_overwrites SET deny = deny | 536870912
    WHERE deny & 262144 != 0 AND allow & 536870912 = 0;
UPDATE admission_policy SET newcomer_restrictions = newcomer_restrictions | 536870912
    WHERE newcomer_restrictions & 262144 != 0;
UPDATE members SET admission_newcomer = admission_newcomer | 536870912
    WHERE admission_newcomer & 262144 != 0;
UPDATE invites SET admission_overrides = json_set(admission_overrides,
        '$.newcomer_restrictions',
        CAST(CAST(json_extract(admission_overrides, '$.newcomer_restrictions') AS INTEGER)
            | 536870912 AS TEXT))
    WHERE json_valid(admission_overrides)
      AND CAST(json_extract(admission_overrides, '$.newcomer_restrictions') AS INTEGER)
          & 262144 != 0;
