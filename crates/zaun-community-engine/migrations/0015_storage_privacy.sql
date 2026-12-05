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

-- Retention (schema.md "Retention and eviction"), swept by the ticker in batches.
-- `retention_count`: the channel's `retention.max_count` (specification §8.2), the most
-- messages kept, NULL for no limit; the oldest beyond it are deleted like messages past
-- `retention_s`.
ALTER TABLE channels ADD COLUMN retention_count INTEGER
    CHECK (retention_count IS NULL OR retention_count > 0);
-- The sweeps of the audit log (180 days), slowmode state (6 h) and expired bans.
CREATE INDEX audit_by_time ON audit_log (created_at);
CREATE INDEX slowmode_by_time ON slowmode_state (last_ms);
CREATE INDEX bans_expiry ON bans (expires_at) WHERE expires_at IS NOT NULL;

-- Idempotency records: at most 1 000 per member, the oldest evicted when one is stored
-- (through this index); an `invite.create` record no longer keeps the link with its secret
-- (the host derives the secret again for a replay). Stored records that hold a link are
-- deleted: a retry of such a command runs again.
CREATE INDEX idempotency_by_member ON idempotency (community_id, member_id, created_at);
DELETE FROM idempotency WHERE command = 'invite.create';

-- Child indexes of foreign keys to members and channels: deleting a member (a pending one
-- whose request expired, for example) or a channel looks up its children through them
-- instead of scanning each child table.
CREATE INDEX messages_by_author ON messages (community_id, author_member_id, created_at);
CREATE INDEX reactions_by_member ON reactions (community_id, member_id);
CREATE INDEX audit_by_actor ON audit_log (community_id, actor_member_id);
CREATE INDEX attachments_by_uploader ON attachments (community_id, uploader_id);
CREATE INDEX attachments_by_channel ON attachments (community_id, channel_id);
CREATE INDEX floors_by_channel ON member_channel_floor (community_id, channel_id);
CREATE INDEX invites_by_creator ON invites (community_id, created_by);
CREATE INDEX slowmode_by_member ON slowmode_state (community_id, member_id);
CREATE INDEX reports_by_target ON reports (community_id, target_member_id);
