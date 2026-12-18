-- Direct-message requests between members (specification §8.15.1, ADR-0025).

-- A pending or declined request. The sealed link that answers one is not kept here: it goes
-- out in the requester's `dm.request.accepted` (which the host can't open), and an accepted,
-- cancelled or expired request is deleted. A declined one stays (state
-- 'declined') until it expires, so the requester can't ask again at once and still sees it
-- pending.
CREATE TABLE dm_requests (
    community_id  BLOB NOT NULL,
    request_id    BLOB NOT NULL CHECK (length(request_id) = 16),
    from_member   BLOB NOT NULL,
    to_member     BLOB NOT NULL,
    note          TEXT,
    kem_pk        BLOB NOT NULL,
    sig           BLOB NOT NULL,
    created_at    INTEGER NOT NULL,
    expires_at    INTEGER NOT NULL,
    state         TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'declined')),
    PRIMARY KEY (community_id, request_id),
    CHECK (from_member != to_member),
    FOREIGN KEY (community_id, from_member) REFERENCES members (community_id, member_id) ON DELETE CASCADE,
    FOREIGN KEY (community_id, to_member) REFERENCES members (community_id, member_id) ON DELETE CASCADE
) STRICT;
CREATE INDEX dm_requests_from ON dm_requests (community_id, from_member, created_at);
CREATE INDEX dm_requests_to ON dm_requests (community_id, to_member, created_at);
CREATE INDEX dm_requests_due ON dm_requests (expires_at);

-- Members whose requests `member_id` blocked in the community.
CREATE TABLE dm_blocks (
    community_id  BLOB NOT NULL,
    member_id     BLOB NOT NULL,
    blocked       BLOB NOT NULL,
    created_at    INTEGER NOT NULL,
    PRIMARY KEY (community_id, member_id, blocked),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id) ON DELETE CASCADE,
    FOREIGN KEY (community_id, blocked) REFERENCES members (community_id, member_id) ON DELETE CASCADE
) STRICT;

-- Who may send the member requests: 'everyone' (the default) or 'nobody'.
ALTER TABLE member_settings ADD COLUMN dm_requests TEXT NOT NULL DEFAULT 'everyone'
    CHECK (dm_requests IN ('everyone', 'nobody'));
