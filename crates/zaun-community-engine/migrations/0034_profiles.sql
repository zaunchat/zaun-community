-- Extended profiles (specification §8.3 "Profiles", §8.1 "Community pictures"): a member's
-- bio and banner in its community, and the community's own icon and banner. Pictures are
-- files in the expression store by hash, as avatars are; these rows say whose they are.
-- Also (§8.14) the options a slash command was given, for the metadata of its answers.

CREATE TABLE member_bios (
    community_id BLOB NOT NULL,
    member_id    BLOB NOT NULL,
    bio          TEXT NOT NULL CHECK (length(bio) BETWEEN 1 AND 190),
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, member_id),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id)
        ON DELETE CASCADE
) STRICT;

CREATE TABLE member_banners (
    community_id BLOB NOT NULL,
    member_id    BLOB NOT NULL,
    sha3_256     BLOB NOT NULL CHECK (length(sha3_256) = 32),
    media_type   TEXT NOT NULL
        CHECK (media_type IN ('image/webp', 'image/png', 'image/jpeg', 'image/gif')),
    animated     INTEGER NOT NULL CHECK (animated IN (0, 1)),
    size         INTEGER NOT NULL CHECK (size BETWEEN 1 AND 1048576),
    width        INTEGER NOT NULL CHECK (width BETWEEN 1 AND 1500),
    height       INTEGER NOT NULL CHECK (height BETWEEN 1 AND 500),
    focus        INTEGER CHECK (focus IS NULL OR focus BETWEEN 0 AND 100),
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, member_id),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id)
        ON DELETE CASCADE
) STRICT;
CREATE INDEX member_banners_by_hash ON member_banners (community_id, sha3_256);

-- `slot`: 'icon' (square, an avatar's limits) or 'banner' (3:1, a member banner's).
-- `focus` (banners): the crop's vertical position, percent; NULL is the middle.
CREATE TABLE community_pictures (
    community_id BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    slot         TEXT NOT NULL CHECK (slot IN ('icon', 'banner')),
    sha3_256     BLOB NOT NULL CHECK (length(sha3_256) = 32),
    media_type   TEXT NOT NULL
        CHECK (media_type IN ('image/webp', 'image/png', 'image/jpeg', 'image/gif')),
    animated     INTEGER NOT NULL CHECK (animated IN (0, 1)),
    size         INTEGER NOT NULL CHECK (size BETWEEN 1 AND 1048576),
    width        INTEGER NOT NULL CHECK (width BETWEEN 1 AND 1500),
    height       INTEGER NOT NULL CHECK (height BETWEEN 1 AND 512),
    focus        INTEGER CHECK (focus IS NULL OR (slot = 'banner' AND focus BETWEEN 0 AND 100)),
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, slot)
) STRICT;
CREATE INDEX community_pictures_by_hash ON community_pictures (community_id, sha3_256);

-- An image goes to the trash once no row of its community names it. The engine's sweep checks
-- every user again before it deletes the file, so the older triggers (which do not look at
-- these tables) can only trash an image early, never lose one.
CREATE TRIGGER member_banners_trash AFTER DELETE ON member_banners
    WHEN NOT EXISTS (SELECT 1 FROM member_banners
        WHERE community_id = OLD.community_id AND sha3_256 = OLD.sha3_256)
     AND NOT EXISTS (SELECT 1 FROM member_avatars
        WHERE community_id = OLD.community_id AND sha3_256 = OLD.sha3_256)
     AND NOT EXISTS (SELECT 1 FROM community_pictures
        WHERE community_id = OLD.community_id AND sha3_256 = OLD.sha3_256)
     AND NOT EXISTS (SELECT 1 FROM expressions
        WHERE community_id = OLD.community_id AND sha3_256 = OLD.sha3_256)
BEGIN
    INSERT OR IGNORE INTO expression_trash (community_id, sha3_256)
        VALUES (OLD.community_id, OLD.sha3_256);
END;

CREATE TRIGGER community_pictures_trash AFTER DELETE ON community_pictures
    WHEN NOT EXISTS (SELECT 1 FROM community_pictures
        WHERE community_id = OLD.community_id AND sha3_256 = OLD.sha3_256)
     AND NOT EXISTS (SELECT 1 FROM member_banners
        WHERE community_id = OLD.community_id AND sha3_256 = OLD.sha3_256)
     AND NOT EXISTS (SELECT 1 FROM member_avatars
        WHERE community_id = OLD.community_id AND sha3_256 = OLD.sha3_256)
     AND NOT EXISTS (SELECT 1 FROM expressions
        WHERE community_id = OLD.community_id AND sha3_256 = OLD.sha3_256)
BEGIN
    INSERT OR IGNORE INTO expression_trash (community_id, sha3_256)
        VALUES (OLD.community_id, OLD.sha3_256);
END;

-- The pictures being uploaded, one per member (and slot), as `avatar_uploads`.
CREATE TABLE banner_uploads (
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
CREATE INDEX banner_uploads_by_deadline ON banner_uploads (deadline_at);

CREATE TABLE community_icon_uploads (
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
CREATE INDEX community_icon_uploads_by_deadline ON community_icon_uploads (deadline_at);

CREATE TABLE community_banner_uploads (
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
CREATE INDEX community_banner_uploads_by_deadline ON community_banner_uploads (deadline_at);

-- The shareable options of a slash command (JSON), for `interaction_metadata.options`.
ALTER TABLE interactions ADD COLUMN options TEXT;
