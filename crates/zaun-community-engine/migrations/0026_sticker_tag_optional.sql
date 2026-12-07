-- A sticker's related emoji (`tag`) is optional (specification §8.16, 2026-12-08). SQLite can't
-- drop a CHECK, so `expressions` is rebuilt as in 0024 without `kind = 'emoji' OR tag IS NOT
-- NULL`; every row, its index and its trash trigger come back as they were. Nothing references
-- `expressions` by foreign key.

DROP TRIGGER expressions_trash;

CREATE TABLE expressions_next (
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
    CHECK (kind = 'sticker' OR (description IS NULL AND tag IS NULL))
) STRICT;

INSERT INTO expressions_next
    (community_id, expression_id, kind, name, animated, media_type, sha3_256, size, width,
     height, description, tag, created_at)
SELECT community_id, expression_id, kind, name, animated, media_type, sha3_256, size, width,
       height, description, tag, created_at
FROM expressions;

DROP TABLE expressions;
ALTER TABLE expressions_next RENAME TO expressions;
CREATE INDEX expressions_by_hash ON expressions (community_id, sha3_256);

CREATE TRIGGER expressions_trash AFTER DELETE ON expressions
    WHEN NOT EXISTS (SELECT 1 FROM expressions
        WHERE community_id = OLD.community_id AND sha3_256 = OLD.sha3_256)
BEGIN
    INSERT OR IGNORE INTO expression_trash (community_id, sha3_256)
        VALUES (OLD.community_id, OLD.sha3_256);
END;
