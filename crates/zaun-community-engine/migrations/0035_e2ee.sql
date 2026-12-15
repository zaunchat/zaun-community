-- Encrypted channels (specification §8.18, ADR-0023). A channel's `config.encrypted` marks it;
-- the host keeps its MLS group's public state, never a secret, and messages as members sealed
-- them.

-- A sealed message: `content` is '' and `sealed` holds the MLS application message of epoch
-- `epoch`; both are NULL for ordinary messages (and `sealed` once a message is deleted).
ALTER TABLE messages ADD COLUMN sealed BLOB;
ALTER TABLE messages ADD COLUMN epoch INTEGER CHECK (epoch IS NULL OR epoch >= 0);

-- One group per encrypted channel: the public state (`crypto::mls::ds::HostGroup`), its
-- current epoch and that epoch's signed group info.
CREATE TABLE e2ee_groups (
    community_id BLOB NOT NULL,
    channel_id   BLOB NOT NULL,
    epoch        INTEGER NOT NULL CHECK (epoch >= 0),
    state        BLOB NOT NULL,
    group_info   BLOB NOT NULL,
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, channel_id),
    FOREIGN KEY (community_id, channel_id) REFERENCES channels (community_id, channel_id) ON DELETE CASCADE
) STRICT;

-- The group's members, as its public tree has them (kept with `state`), for audiences and
-- the roster.
CREATE TABLE e2ee_group_members (
    community_id BLOB NOT NULL,
    channel_id   BLOB NOT NULL,
    member_id    BLOB NOT NULL CHECK (length(member_id) = 16),
    leaf         INTEGER NOT NULL CHECK (leaf >= 0),
    PRIMARY KEY (community_id, channel_id, member_id),
    FOREIGN KEY (community_id, channel_id) REFERENCES e2ee_groups (community_id, channel_id) ON DELETE CASCADE
) STRICT;

-- The ratchet tree of each epoch a commit added members in, for those members to join with
-- (`e2ee.group.get` with `epoch`); the group may have moved on by the time they ask. The
-- newest 16 are kept.
CREATE TABLE e2ee_trees (
    community_id BLOB NOT NULL,
    channel_id   BLOB NOT NULL,
    epoch        INTEGER NOT NULL CHECK (epoch >= 0),
    tree         BLOB NOT NULL,
    PRIMARY KEY (community_id, channel_id, epoch),
    FOREIGN KEY (community_id, channel_id) REFERENCES e2ee_groups (community_id, channel_id) ON DELETE CASCADE
) STRICT;

-- Members' key packages. A one-time package is set aside for one channel's pending addition
-- (`reserved_for`) and deleted once a commit uses it; the last-resort one is never used up.
CREATE TABLE e2ee_key_packages (
    community_id BLOB NOT NULL,
    member_id    BLOB NOT NULL,
    kp_hash      BLOB NOT NULL CHECK (length(kp_hash) = 32),  -- SHA3-256 of the bytes
    key_package  BLOB NOT NULL,
    last_resort  INTEGER NOT NULL DEFAULT 0 CHECK (last_resort IN (0, 1)),
    reserved_for BLOB CHECK (reserved_for IS NULL OR length(reserved_for) = 16),
    created_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, member_id, kp_hash),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id) ON DELETE CASCADE
) STRICT;
CREATE INDEX e2ee_key_packages_reserved ON e2ee_key_packages (community_id, reserved_for, member_id)
    WHERE reserved_for IS NOT NULL;
