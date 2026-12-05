-- Deleted and edited text leaves the event log (specification §9.2, §10; schema.md
-- "Retention and eviction").
--
-- `events.subject_id`: the message a `message.created`, `message.updated` or `message.deleted`
-- channel event is about, so a deletion or an edit finds the message's stored events through
-- `events_by_subject` instead of scanning the log. NULL for every other event.
--
-- When a message is deleted (any path: `message.delete`, a ban's purge, a bot's
-- `interaction.original.delete`, retention), its stored `message.created` and
-- `message.updated` events become `message.deleted` events at the same sequence; when it is
-- edited, they carry the edited state. A replay then ends in the same state, and no old text
-- remains for `sync.events`, `sync.resume` or an export.
--
-- Existing rows: the engine sets `subject_id` from each payload and redacts the events of
-- messages already deleted or edited once, at its next start, in one transaction; the
-- `host_meta` row below asks for that pass and is removed by it. Channel-stream events of
-- channels already deleted (their messages went with the channel) are deleted here.

ALTER TABLE events ADD COLUMN subject_id BLOB
    CHECK (subject_id IS NULL OR (length(subject_id) = 16 AND stream = 'channel'));
CREATE INDEX events_by_subject ON events (community_id, subject_id) WHERE subject_id IS NOT NULL;

INSERT OR REPLACE INTO host_meta (k, v) VALUES ('backfill.message_events', x'01');

DELETE FROM events WHERE stream = 'channel' AND NOT EXISTS (
    SELECT 1 FROM channels c
    WHERE c.community_id = events.community_id AND c.channel_id = events.channel_id
);

-- A tombstone also loses the interaction it answered and its protocol flags (schema.md: they
-- are cleared with the content).
UPDATE messages SET interaction_metadata = NULL, wire_flags = 0
    WHERE deleted_at IS NOT NULL AND (interaction_metadata IS NOT NULL OR wire_flags != 0);
