-- Custom emoji and stickers (specification §8.16). The images are files under the host's
-- `zaun-expressions` folder, named by community id and SHA3-256 only; these rows are the
-- catalogue. A name is unique among a community's emoji, and among its stickers.

CREATE TABLE expressions (
    community_id  BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    expression_id BLOB NOT NULL CHECK (length(expression_id) = 16),
    kind          TEXT NOT NULL CHECK (kind IN ('emoji', 'sticker')),
    name          TEXT NOT NULL CHECK (length(name) BETWEEN 2 AND 128),
    animated      INTEGER NOT NULL CHECK (animated IN (0, 1)),
    media_type    TEXT NOT NULL CHECK (media_type IN ('image/png', 'image/gif', 'image/webp')),
    sha3_256      BLOB NOT NULL CHECK (length(sha3_256) = 32),
    size          INTEGER NOT NULL CHECK (size BETWEEN 1 AND 524288),
    width         INTEGER NOT NULL CHECK (width BETWEEN 1 AND 320),
    height        INTEGER NOT NULL CHECK (height BETWEEN 1 AND 320),
    description   TEXT CHECK (description IS NULL OR length(description) BETWEEN 1 AND 400),
    tag           TEXT CHECK (tag IS NULL OR length(tag) BETWEEN 1 AND 64),
    created_at    INTEGER NOT NULL,
    PRIMARY KEY (community_id, expression_id),
    UNIQUE (community_id, kind, name),
    CHECK (kind = 'sticker' OR (description IS NULL AND tag IS NULL)),
    CHECK (kind = 'emoji' OR tag IS NOT NULL)
) STRICT;
CREATE INDEX expressions_by_hash ON expressions (community_id, sha3_256);

-- An image no expression of its community uses any more: the engine's sweep deletes the file,
-- then the row. Not tied to the community, so a deleted community's images go too.
CREATE TABLE expression_trash (
    community_id BLOB NOT NULL,
    sha3_256     BLOB NOT NULL CHECK (length(sha3_256) = 32),
    PRIMARY KEY (community_id, sha3_256)
) STRICT;

CREATE TRIGGER expressions_trash AFTER DELETE ON expressions
    WHEN NOT EXISTS (SELECT 1 FROM expressions
        WHERE community_id = OLD.community_id AND sha3_256 = OLD.sha3_256)
BEGIN
    INSERT OR IGNORE INTO expression_trash (community_id, sha3_256)
        VALUES (OLD.community_id, OLD.sha3_256);
END;

-- The stickers a message shows, in order. They stay after the sticker is deleted (clients
-- show a placeholder) and go with the message's content.
CREATE TABLE message_stickers (
    community_id  BLOB NOT NULL,
    message_id    BLOB NOT NULL,
    position      INTEGER NOT NULL CHECK (position BETWEEN 0 AND 2),
    expression_id BLOB NOT NULL CHECK (length(expression_id) = 16),
    PRIMARY KEY (community_id, message_id, position),
    FOREIGN KEY (community_id, message_id) REFERENCES messages (community_id, message_id)
        ON DELETE CASCADE
) STRICT;

CREATE TRIGGER messages_tombstone_stickers AFTER UPDATE OF content ON messages
    WHEN NEW.content IS NULL AND OLD.content IS NOT NULL
BEGIN
    DELETE FROM message_stickers
        WHERE community_id = NEW.community_id AND message_id = NEW.message_id;
END;

-- The image a member is uploading (`expression.upload`), one per member: replaced by a new
-- image, gone at `expression.create` or past `deadline_at` (an hour after the last piece).
CREATE TABLE expression_uploads (
    community_id BLOB NOT NULL,
    member_id    BLOB NOT NULL,
    sha3_256     BLOB NOT NULL CHECK (length(sha3_256) = 32),
    size         INTEGER NOT NULL CHECK (size BETWEEN 1 AND 524288),
    data         BLOB NOT NULL CHECK (length(data) <= size),
    deadline_at  INTEGER NOT NULL,
    PRIMARY KEY (community_id, member_id),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id)
        ON DELETE CASCADE
) STRICT;
CREATE INDEX expression_uploads_by_deadline ON expression_uploads (deadline_at);

-- Creating, renaming and deleting an expression are audited with the target kind
-- `expression`; `audit_log`'s CHECK lists target kinds, so it is rebuilt as in 0019.
CREATE TABLE audit_log_next (
    seq             INTEGER PRIMARY KEY AUTOINCREMENT,   -- internal order; never sent
    audit_id        BLOB NOT NULL CHECK (length(audit_id) = 16),  -- the spec's AuditId
    community_id    BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    actor_member_id BLOB CHECK (actor_member_id IS NULL OR length(actor_member_id) = 16),  -- NULL = the host
    action          TEXT NOT NULL,                -- e.g. 'member.ban', 'role.update'
    target_kind     TEXT NOT NULL CHECK (target_kind IN ('community', 'channel', 'role', 'member', 'message', 'invite', 'admission_policy', 'lockdown', 'report', 'public_distribution', 'expression')),
    target_id       BLOB,
    channel_id      BLOB,                         -- lets the listing hide entries about hidden channels
    reason          TEXT CHECK (reason IS NULL OR length(reason) <= 512),
    changes         TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(changes)),
    created_at      INTEGER NOT NULL,
    UNIQUE (community_id, audit_id),
    CHECK (actor_member_id IS NOT NULL OR action IN ('lockdown.expire', 'membership.probation_end', 'membership.restore',
        'bot.install', 'bot.update', 'bot.grant', 'bot.enable', 'bot.disable', 'bot.remove', 'bot.register',
        'bot.configure', 'bot.crashed')),
    CHECK (action != 'lockdown.expire' OR actor_member_id IS NULL),
    FOREIGN KEY (community_id, actor_member_id) REFERENCES members (community_id, member_id)
) STRICT;

INSERT INTO audit_log_next (seq, audit_id, community_id, actor_member_id, action, target_kind,
    target_id, channel_id, reason, changes, created_at)
SELECT seq, audit_id, community_id, actor_member_id, action, target_kind, target_id, channel_id,
    reason, changes, created_at FROM audit_log;

DROP TABLE audit_log;
ALTER TABLE audit_log_next RENAME TO audit_log;
CREATE INDEX audit_by_community ON audit_log (community_id, seq);
CREATE INDEX audit_by_time ON audit_log (created_at);
CREATE INDEX audit_by_actor ON audit_log (community_id, actor_member_id);
