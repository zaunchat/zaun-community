-- The member and role mentions the host honoured (specification §8.5), so `message.history`
-- returns them like `message.created` did: a JSON object `{"members": [...], "roles": [...]}`,
-- NULL when the message mentions no member and no role. `@everyone` stays the
-- `flags & 1` bit. A tombstone clears it with the content.

ALTER TABLE messages ADD COLUMN mentions TEXT CHECK (mentions IS NULL OR content IS NOT NULL);
