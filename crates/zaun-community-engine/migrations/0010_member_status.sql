-- A member's custom status (specification §8.3 `member.status.set`): text and emoji shown
-- with the member until `expires_at` (NULL: until changed). Live presence (online, idle,
-- dnd, activity) is never stored (§10.5).

CREATE TABLE member_status (
    community_id BLOB NOT NULL,
    member_id    BLOB NOT NULL,
    text         TEXT CHECK (text IS NULL OR length(text) BETWEEN 1 AND 512),
    emoji        TEXT CHECK (emoji IS NULL OR length(emoji) BETWEEN 1 AND 64),
    expires_at   INTEGER,
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, member_id),
    CHECK (text IS NOT NULL OR emoji IS NOT NULL),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id)
        ON DELETE CASCADE
) STRICT;
CREATE INDEX member_status_expiry ON member_status (expires_at) WHERE expires_at IS NOT NULL;
