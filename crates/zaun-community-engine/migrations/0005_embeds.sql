-- Message embeds (specification §8.5): the message's embeds as the JSON array the author sent,
-- NULL when it has none. Embed pictures are attachments of the same message, so this column
-- holds no file and no remote address to fetch. A tombstone clears it with the content.

ALTER TABLE messages ADD COLUMN embeds TEXT CHECK (embeds IS NULL OR content IS NOT NULL);
