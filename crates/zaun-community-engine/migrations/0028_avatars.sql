-- Member avatars (specification §8.3 "Avatars"). The image is a file in the expression store
-- (`zaun-expressions/<community>/<sha3>`, shared with custom emoji and stickers by hash);
-- this row says whose it is. One per member, gone with the membership.

CREATE TABLE member_avatars (
    community_id BLOB NOT NULL,
    member_id    BLOB NOT NULL,
    sha3_256     BLOB NOT NULL CHECK (length(sha3_256) = 32),
    media_type   TEXT NOT NULL
        CHECK (media_type IN ('image/webp', 'image/png', 'image/jpeg', 'image/gif')),
    animated     INTEGER NOT NULL CHECK (animated IN (0, 1)),
    size         INTEGER NOT NULL CHECK (size BETWEEN 1 AND 1048576),
    width        INTEGER NOT NULL CHECK (width BETWEEN 1 AND 512),
    height       INTEGER NOT NULL CHECK (height BETWEEN 1 AND 512),
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, member_id),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id)
        ON DELETE CASCADE
) STRICT;
CREATE INDEX member_avatars_by_hash ON member_avatars (community_id, sha3_256);

-- An image goes to the trash once neither an expression nor an avatar of its community uses
-- it; the engine's sweep checks both again before it deletes the file.
CREATE TRIGGER member_avatars_trash AFTER DELETE ON member_avatars
    WHEN NOT EXISTS (SELECT 1 FROM member_avatars
        WHERE community_id = OLD.community_id AND sha3_256 = OLD.sha3_256)
     AND NOT EXISTS (SELECT 1 FROM expressions
        WHERE community_id = OLD.community_id AND sha3_256 = OLD.sha3_256)
BEGIN
    INSERT OR IGNORE INTO expression_trash (community_id, sha3_256)
        VALUES (OLD.community_id, OLD.sha3_256);
END;

DROP TRIGGER expressions_trash;
CREATE TRIGGER expressions_trash AFTER DELETE ON expressions
    WHEN NOT EXISTS (SELECT 1 FROM expressions
        WHERE community_id = OLD.community_id AND sha3_256 = OLD.sha3_256)
     AND NOT EXISTS (SELECT 1 FROM member_avatars
        WHERE community_id = OLD.community_id AND sha3_256 = OLD.sha3_256)
BEGIN
    INSERT OR IGNORE INTO expression_trash (community_id, sha3_256)
        VALUES (OLD.community_id, OLD.sha3_256);
END;

-- The avatar image a member is uploading (`member.avatar.upload`), one per member, as
-- `expression_uploads`: replaced by a new image, gone at `member.avatar.set` or past
-- `deadline_at` (an hour after the last piece).
CREATE TABLE avatar_uploads (
    community_id BLOB NOT NULL,
    member_id    BLOB NOT NULL,
    sha3_256     BLOB NOT NULL CHECK (length(sha3_256) = 32),
    size         INTEGER NOT NULL CHECK (size BETWEEN 1 AND 1048576),
    data         BLOB NOT NULL CHECK (length(data) <= size),
    deadline_at  INTEGER NOT NULL,
    PRIMARY KEY (community_id, member_id),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id)
        ON DELETE CASCADE
) STRICT;
CREATE INDEX avatar_uploads_by_deadline ON avatar_uploads (deadline_at);
