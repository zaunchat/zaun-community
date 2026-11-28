-- Host-wide key-value settings: host id, public key bundle, schema notes.
CREATE TABLE host_meta (
    k TEXT PRIMARY KEY,
    v BLOB NOT NULL
) STRICT;

-- One row per hosted community. The signed descriptor and delegation are stored as the
-- exact canonical bytes that were verified (ADR-0006), never re-encoded.
CREATE TABLE communities (
    community_id      BLOB PRIMARY KEY CHECK (length(community_id) = 32),
    descriptor        BLOB NOT NULL,              -- canonical bytes; includes rotation chain, min_suite, discovery, icon hash
    descriptor_sig    BLOB NOT NULL,              -- hybrid signature
    revision          INTEGER NOT NULL CHECK (revision >= 0),
    delegation        BLOB NOT NULL,              -- canonical bytes, names this host
    delegation_sig    BLOB NOT NULL,
    delegation_epoch  INTEGER NOT NULL CHECK (delegation_epoch >= 0),
    owner_member_id   BLOB CHECK (owner_member_id IS NULL OR length(owner_member_id) = 16),
    state             TEXT NOT NULL CHECK (state IN ('active', 'suspended', 'deleted')),
    settings          TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(settings)),  -- host-side, MANAGE_COMMUNITY
    created_at        INTEGER NOT NULL,
    FOREIGN KEY (community_id, owner_member_id) REFERENCES members (community_id, member_id)
        DEFERRABLE INITIALLY DEFERRED             -- owner row is inserted in the same txn
) STRICT;

-- Every descriptor revision this host accepted, for audit and for serving stale clients
-- the chain they need. Revisions only grow.
CREATE TABLE community_descriptor_history (
    community_id   BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    revision       INTEGER NOT NULL,
    descriptor     BLOB NOT NULL,
    descriptor_sig BLOB NOT NULL,
    received_at    INTEGER NOT NULL,
    PRIMARY KEY (community_id, revision)
) STRICT;

-- Members. Rows outlive membership (state 'left' or 'banned') because messages, reports and
-- audit entries reference their authors. A returning member key reuses its row and goes
-- through admission again (ADR-0016): nothing of its old state is restored.
-- Lifecycle (governance.md): pending -> probation -> active; suspended; banned; left.
CREATE TABLE members (
    community_id      BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    member_id         BLOB NOT NULL CHECK (length(member_id) = 16),
    member_key        BLOB NOT NULL,              -- canonical composite public key (ADR-0011)
    member_key_hash   BLOB NOT NULL CHECK (length(member_key_hash) = 32),
    nickname          TEXT,
    state             TEXT NOT NULL CHECK (state IN ('pending', 'probation', 'active', 'suspended', 'banned', 'left')),
    state_before_suspension TEXT CHECK (state_before_suspension IS NULL OR state_before_suspension IN ('probation', 'active')),
    exit_reason       TEXT CHECK (exit_reason IS NULL OR exit_reason IN ('left', 'kicked', 'rejected')),  -- an expired pending member is deleted, not kept
    requested_at      INTEGER NOT NULL,           -- first admission step for this key
    joined_at         INTEGER,                    -- set when it first leaves 'pending'
    approved_at       INTEGER,
    approved_by       BLOB CHECK (approved_by IS NULL OR length(approved_by) = 16),
    probation_until   INTEGER,                    -- NULL once active
    suspended_until   INTEGER,                    -- NULL = until restored
    left_at           INTEGER,
    timeout_until     INTEGER,                    -- NULL or a past time = not timed out
    invited_by_invite BLOB CHECK (invited_by_invite IS NULL OR length(invited_by_invite) = 16), -- moderators only
    sponsor_member_id BLOB CHECK (sponsor_member_id IS NULL OR length(sponsor_member_id) = 16), -- moderators only
    PRIMARY KEY (community_id, member_id),
    UNIQUE (community_id, member_key_hash),
    CHECK ((state = 'suspended') = (state_before_suspension IS NOT NULL)),
    CHECK ((state = 'left') = (exit_reason IS NOT NULL)),
    CHECK (state != 'probation' OR probation_until IS NOT NULL),
    CHECK (state IN ('pending', 'left', 'banned') OR joined_at IS NOT NULL),  -- a pending key may be banned
    FOREIGN KEY (community_id, approved_by) REFERENCES members (community_id, member_id),
    FOREIGN KEY (community_id, sponsor_member_id) REFERENCES members (community_id, member_id)
) STRICT;
CREATE INDEX members_by_state ON members (community_id, state);
-- The per-second membership timers read only due rows (service/mbr_timers.rs).
CREATE INDEX members_probation_due ON members (probation_until) WHERE state = 'probation';
CREATE INDEX members_suspension_due ON members (suspended_until)
    WHERE state = 'suspended' AND suspended_until IS NOT NULL;

-- Transport connections: the binding that authenticates every command (ADR-0005).
-- (transport, transport_ref) is the adapter's own handle, e.g. ('simplex', '<friend i64>').
CREATE TABLE connections (
    conn_id       INTEGER PRIMARY KEY,            -- host-local ConnectionId
    transport     TEXT NOT NULL,
    transport_ref TEXT NOT NULL,
    state         TEXT NOT NULL CHECK (state IN ('unbound', 'bound', 'closing')),
    community_id  BLOB,
    member_id     BLOB,
    created_at    INTEGER NOT NULL,
    deadline_at   INTEGER,                        -- unbound only: redeem/create by then
    last_seen_at  INTEGER NOT NULL,
    UNIQUE (transport, transport_ref),
    UNIQUE (community_id, member_id),             -- one connection per member in v1
    CHECK ((state = 'unbound') = (community_id IS NULL)),
    CHECK ((community_id IS NULL) = (member_id IS NULL)),
    CHECK (state != 'unbound' OR deadline_at IS NOT NULL),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id)
        ON DELETE CASCADE
) STRICT;
CREATE INDEX connections_unbound_deadline ON connections (deadline_at) WHERE state = 'unbound';

-- Roles. Position is unique per community. Reorders write negative temporary positions
-- first, because SQLite UNIQUE constraints cannot be deferred.
CREATE TABLE roles (
    community_id BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    role_id      BLOB NOT NULL CHECK (length(role_id) = 16),
    name         TEXT NOT NULL,
    permissions  INTEGER NOT NULL,
    position     INTEGER NOT NULL,
    color        INTEGER CHECK (color IS NULL OR color BETWEEN 0 AND 16777215),
    hoist        INTEGER NOT NULL DEFAULT 0 CHECK (hoist IN (0, 1)),
    mentionable  INTEGER NOT NULL DEFAULT 0 CHECK (mentionable IN (0, 1)),
    created_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, role_id),
    UNIQUE (community_id, position),
    CHECK ((role_id = zeroblob(16)) = (position = 0))   -- @everyone, and only it, at 0
) STRICT;

-- Role assignments. @everyone is implicit and never stored.
CREATE TABLE member_roles (
    community_id BLOB NOT NULL,
    member_id    BLOB NOT NULL,
    role_id      BLOB NOT NULL CHECK (role_id != zeroblob(16)),
    PRIMARY KEY (community_id, member_id, role_id),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id) ON DELETE CASCADE,
    FOREIGN KEY (community_id, role_id) REFERENCES roles (community_id, role_id) ON DELETE CASCADE
) STRICT;
CREATE INDEX member_roles_by_role ON member_roles (community_id, role_id);

-- Channels and categories. A parent must be a category with no parent itself; the service
-- checks that (SQLite CHECK cannot look at another row).
CREATE TABLE channels (
    community_id     BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    channel_id       BLOB NOT NULL CHECK (length(channel_id) = 16),
    kind             TEXT NOT NULL CHECK (kind IN ('category', 'text', 'voice', 'announcement', 'forum', 'stage')),
    name             TEXT NOT NULL,
    topic            TEXT,
    parent_id        BLOB,
    position         INTEGER NOT NULL,
    sync_with_parent INTEGER NOT NULL DEFAULT 0 CHECK (sync_with_parent IN (0, 1)),
    slowmode_s       INTEGER NOT NULL DEFAULT 0 CHECK (slowmode_s BETWEEN 0 AND 21600),
    locked           INTEGER NOT NULL DEFAULT 0 CHECK (locked IN (0, 1)),      -- permissions.md §3.3 7d
    retention_s      INTEGER CHECK (retention_s IS NULL OR retention_s > 0),  -- NULL = keep
    history_access   TEXT NOT NULL DEFAULT 'full'
                     CHECK (history_access IN ('none', 'since_joined', 'last_n', 'full')),  -- ADR-0014
    history_last_n   INTEGER CHECK (history_last_n IS NULL OR history_last_n BETWEEN 1 AND 10000),
    history_policy_rev INTEGER NOT NULL DEFAULT 1,  -- current row in channel_history_policies
    config           TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(config)),   -- kind-specific
    created_at       INTEGER NOT NULL,
    PRIMARY KEY (community_id, channel_id),
    CHECK (kind != 'category' OR parent_id IS NULL),
    CHECK (parent_id IS NOT NULL OR sync_with_parent = 0),
    CHECK ((history_access = 'last_n') = (history_last_n IS NOT NULL)),
    FOREIGN KEY (community_id, parent_id) REFERENCES channels (community_id, channel_id)
) STRICT;
CREATE INDEX channels_by_parent ON channels (community_id, parent_id, position);

-- Every history policy a channel has had (ADR-0014). Messages store the revision in force when
-- they were accepted; a read must satisfy both that revision and the current one.
CREATE TABLE channel_history_policies (
    community_id BLOB NOT NULL,
    channel_id   BLOB NOT NULL,
    rev          INTEGER NOT NULL CHECK (rev >= 1),
    access       TEXT NOT NULL CHECK (access IN ('none', 'since_joined', 'last_n', 'full')),
    last_n       INTEGER CHECK (last_n IS NULL OR last_n BETWEEN 1 AND 10000),
    created_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, channel_id, rev),
    CHECK ((access = 'last_n') = (last_n IS NOT NULL)),
    FOREIGN KEY (community_id, channel_id) REFERENCES channels (community_id, channel_id) ON DELETE CASCADE
) STRICT;

-- Per-member read floor per channel (ADR-0014): channel_seq values below floor_seq are not
-- readable by this member and are reported as the floor, not as a gap. Written in the same
-- transaction as admission and as any change that grants VIEW_CHANNEL. A missing row is read
-- as floor = current head (fail closed).
CREATE TABLE member_channel_floor (
    community_id BLOB NOT NULL,
    member_id    BLOB NOT NULL,
    channel_id   BLOB NOT NULL,
    floor_seq    INTEGER NOT NULL CHECK (floor_seq >= 1),
    set_at       INTEGER NOT NULL,
    PRIMARY KEY (community_id, member_id, channel_id),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id) ON DELETE CASCADE,
    FOREIGN KEY (community_id, channel_id) REFERENCES channels (community_id, channel_id) ON DELETE CASCADE
) STRICT;

-- Overrides on a channel or category (permissions.md §2.2).
CREATE TABLE permission_overwrites (
    community_id BLOB NOT NULL,
    channel_id   BLOB NOT NULL,
    target_kind  TEXT NOT NULL CHECK (target_kind IN ('role', 'member')),
    target_id    BLOB NOT NULL CHECK (length(target_id) = 16),
    allow        INTEGER NOT NULL,
    deny         INTEGER NOT NULL,
    PRIMARY KEY (community_id, channel_id, target_kind, target_id),
    CHECK ((allow & deny) = 0),
    CHECK (allow != 0 OR deny != 0),
    FOREIGN KEY (community_id, channel_id) REFERENCES channels (community_id, channel_id) ON DELETE CASCADE
) STRICT;
-- target_id is polymorphic, so role/member deletion removes overrides in the same
-- transaction in the service; this index makes that cheap.
CREATE INDEX overwrites_by_target ON permission_overwrites (community_id, target_kind, target_id);

-- Invitations. Only SHA3-256("zaun/invite-secret/v1" || 0x00 || secret) is stored; the secret
-- is shown once at creation and never logged. permissions.md §4.7 governs every flag.
CREATE TABLE invites (
    community_id        BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    invite_id           BLOB NOT NULL CHECK (length(invite_id) = 16),
    secret_hash         BLOB NOT NULL UNIQUE CHECK (length(secret_hash) = 32),
    created_by          BLOB NOT NULL,
    channel_id          BLOB,                     -- landing channel, optional
    max_uses            INTEGER CHECK (max_uses IS NULL OR max_uses > 0),
    uses                INTEGER NOT NULL DEFAULT 0 CHECK (uses >= 0),
    expires_at          INTEGER,
    revoked_at          INTEGER,
    revoked_reason      TEXT CHECK (revoked_reason IS NULL OR revoked_reason IN ('manual', 'creator_banned', 'lockdown', 'issuer_privilege_revoked')),
    requires_approval   INTEGER NOT NULL DEFAULT 0 CHECK (requires_approval IN (0, 1)),
    pre_approved        INTEGER NOT NULL DEFAULT 0 CHECK (pre_approved IN (0, 1)),   -- issuer held APPROVE_MEMBERS
    sponsored           INTEGER NOT NULL DEFAULT 0 CHECK (sponsored IN (0, 1)),      -- sponsor = created_by
    admission_overrides TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(admission_overrides)), -- stricter only
    created_at          INTEGER NOT NULL,
    PRIMARY KEY (community_id, invite_id),
    CHECK (max_uses IS NULL OR uses <= max_uses),
    CHECK (NOT (requires_approval = 1 AND pre_approved = 1)),
    FOREIGN KEY (community_id, created_by) REFERENCES members (community_id, member_id),
    -- Deleting the landing channel deletes its invitations (a composite ON DELETE SET NULL would
    -- also null community_id, which SQLite then rejects).
    FOREIGN KEY (community_id, channel_id) REFERENCES channels (community_id, channel_id) ON DELETE CASCADE
) STRICT;

CREATE TABLE invite_roles (
    community_id BLOB NOT NULL,
    invite_id    BLOB NOT NULL,
    role_id      BLOB NOT NULL,
    PRIMARY KEY (community_id, invite_id, role_id),
    FOREIGN KEY (community_id, invite_id) REFERENCES invites (community_id, invite_id) ON DELETE CASCADE,
    FOREIGN KEY (community_id, role_id) REFERENCES roles (community_id, role_id) ON DELETE CASCADE
) STRICT;

-- Bans are keyed by the member key hash: a new display name, a new connection or a
-- re-registration of the same key does not escape a ban. A new member key does (documented
-- limitation of pseudonymous identities, governance.md). Bans are part of the export bundle
-- (ADR-0013) and are re-imported keyed by the same hash, so they survive migration.
CREATE TABLE bans (
    community_id    BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    ban_id          BLOB NOT NULL CHECK (length(ban_id) = 16),   -- returned by member.ban, taken by member.unban
    member_key_hash BLOB NOT NULL CHECK (length(member_key_hash) = 32),
    member_id       BLOB NOT NULL,
    actor_member_id BLOB NOT NULL,
    reason          TEXT,
    created_at      INTEGER NOT NULL,
    expires_at      INTEGER,                      -- NULL = permanent
    PRIMARY KEY (community_id, member_key_hash),
    UNIQUE (community_id, ban_id),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id),
    FOREIGN KEY (community_id, actor_member_id) REFERENCES members (community_id, member_id)
) STRICT;

-- Messages: the durable history served by message.history. A deletion keeps a tombstone
-- (content NULL) so channel sequences and replies stay consistent.
CREATE TABLE messages (
    community_id     BLOB NOT NULL,
    channel_id       BLOB NOT NULL,
    message_id       BLOB NOT NULL CHECK (length(message_id) = 16),
    created_seq      INTEGER NOT NULL,            -- channel_seq of message.created
    author_member_id BLOB NOT NULL,
    content          TEXT,                        -- NULL once deleted
    reply_to         BLOB,
    flags            INTEGER NOT NULL DEFAULT 0,  -- e.g. mention_everyone honoured
    policy_rev       INTEGER NOT NULL,            -- channel_history_policies.rev at acceptance
    created_at       INTEGER NOT NULL,
    edited_at        INTEGER,
    deleted_at       INTEGER,
    PRIMARY KEY (community_id, message_id),
    UNIQUE (community_id, channel_id, created_seq),
    CHECK ((deleted_at IS NULL) = (content IS NOT NULL)),
    FOREIGN KEY (community_id, channel_id) REFERENCES channels (community_id, channel_id) ON DELETE CASCADE,
    FOREIGN KEY (community_id, author_member_id) REFERENCES members (community_id, member_id),
    FOREIGN KEY (community_id, channel_id, policy_rev)
        REFERENCES channel_history_policies (community_id, channel_id, rev)
) STRICT;
CREATE INDEX messages_by_time ON messages (community_id, channel_id, created_at);

-- Attachments the host accepted (ADR-0014). The host is the archive; an XFTP description is a
-- short-lived download handle, cached until it expires, never an archival reference.
CREATE TABLE attachments (
    community_id    BLOB NOT NULL,
    attachment_id   BLOB NOT NULL CHECK (length(attachment_id) = 16),
    message_id      BLOB NOT NULL,
    uploader_id     BLOB NOT NULL,
    file_name       TEXT NOT NULL CHECK (length(file_name) BETWEEN 1 AND 255),
    media_type      TEXT NOT NULL,
    size            INTEGER NOT NULL CHECK (size > 0),
    sha3_256        BLOB NOT NULL CHECK (length(sha3_256) = 32),
    storage_path    TEXT,                         -- relative to storage_dir/attachments; never user-chosen
    state           TEXT NOT NULL CHECK (state IN ('receiving', 'stored', 'expired', 'removed')),
    xftp_handle     TEXT,                         -- cached XFTP description for downloads
    xftp_expires_at INTEGER,
    created_at      INTEGER NOT NULL,
    PRIMARY KEY (community_id, attachment_id),
    CHECK ((state = 'stored') = (storage_path IS NOT NULL)),
    CHECK ((xftp_handle IS NULL) = (xftp_expires_at IS NULL)),
    FOREIGN KEY (community_id, message_id) REFERENCES messages (community_id, message_id) ON DELETE CASCADE,
    FOREIGN KEY (community_id, uploader_id) REFERENCES members (community_id, member_id)
) STRICT;
CREATE INDEX attachments_by_message ON attachments (community_id, message_id);
CREATE INDEX attachments_xftp_expiry ON attachments (xftp_expires_at) WHERE xftp_handle IS NOT NULL;

CREATE TABLE reactions (
    community_id BLOB NOT NULL,
    message_id   BLOB NOT NULL,
    member_id    BLOB NOT NULL,
    emoji        TEXT NOT NULL,
    created_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, message_id, member_id, emoji),
    FOREIGN KEY (community_id, message_id) REFERENCES messages (community_id, message_id) ON DELETE CASCADE,
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id)
) STRICT;

-- Every accepted event (ADR-0007). event_id is internal and never sent to clients.
-- Channel-stream events carry (channel_id, channel_seq); member-stream events have neither
-- and reach members through member_stream rows; live-only events are not stored.
CREATE TABLE events (
    event_id     INTEGER PRIMARY KEY AUTOINCREMENT,
    community_id BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    stream       TEXT NOT NULL CHECK (stream IN ('channel', 'member')),
    channel_id   BLOB,
    channel_seq  INTEGER,
    type         TEXT NOT NULL,                   -- e.g. 'message.created'
    payload      BLOB NOT NULL,                   -- the accepted event's JSON body
    created_at   INTEGER NOT NULL,
    CHECK ((stream = 'channel') = (channel_id IS NOT NULL)),
    CHECK ((channel_id IS NULL) = (channel_seq IS NULL)),
    UNIQUE (community_id, channel_id, channel_seq)
) STRICT;
CREATE INDEX events_by_time ON events (created_at);

-- Next sequence and the oldest one still retained, per channel and per member.
CREATE TABLE channel_counters (
    community_id BLOB NOT NULL,
    channel_id   BLOB NOT NULL,
    next_seq     INTEGER NOT NULL DEFAULT 1,
    low_seq      INTEGER NOT NULL DEFAULT 1,      -- events below this were pruned
    PRIMARY KEY (community_id, channel_id),
    FOREIGN KEY (community_id, channel_id) REFERENCES channels (community_id, channel_id) ON DELETE CASCADE
) STRICT;

CREATE TABLE member_counters (
    community_id BLOB NOT NULL,
    member_id    BLOB NOT NULL,
    next_seq     INTEGER NOT NULL DEFAULT 1,
    low_seq      INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (community_id, member_id),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id) ON DELETE CASCADE
) STRICT;

-- The per-member journal: which member-stream events this member may see, in order.
-- Written in the same transaction as the event, for the members who could see it then.
CREATE TABLE member_stream (
    community_id BLOB NOT NULL,
    member_id    BLOB NOT NULL,
    member_seq   INTEGER NOT NULL,
    event_id     INTEGER NOT NULL REFERENCES events (event_id) ON DELETE CASCADE,
    PRIMARY KEY (community_id, member_id, member_seq),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id) ON DELETE CASCADE
) STRICT;
CREATE INDEX member_stream_by_event ON member_stream (event_id);

-- Transactional outbox. A row exists from commit until every recipient that was active when it
-- was committed has acknowledged it (sync.ack) or has become stalled (ADR-0009); stalled
-- members catch up by sync.resume, which reads events and member_stream, not the outbox.
-- Recipients are computed at delivery time.
CREATE TABLE outbox (
    event_id        INTEGER PRIMARY KEY REFERENCES events (event_id) ON DELETE CASCADE,
    state           TEXT NOT NULL CHECK (state IN ('pending', 'done')),
    attempts        INTEGER NOT NULL DEFAULT 0,
    next_attempt_at INTEGER NOT NULL,
    done_at         INTEGER,
    CHECK ((state = 'done') = (done_at IS NOT NULL))
) STRICT;
CREATE INDEX outbox_pending ON outbox (next_attempt_at) WHERE state = 'pending';

-- Idempotency (spec: request correlation). The stored response is replayed for a repeated
-- request_id. community.create and invite.redeem store theirs under the community and member
-- they created, in the same transaction, so a retry on the now-bound connection finds it.
CREATE TABLE idempotency (
    community_id BLOB NOT NULL,
    member_id    BLOB NOT NULL,
    request_id   BLOB NOT NULL CHECK (length(request_id) = 16),
    command      TEXT NOT NULL,
    body_hash    BLOB NOT NULL CHECK (length(body_hash) = 32), -- same id, different body => error
    response     BLOB NOT NULL,
    created_at   INTEGER NOT NULL,
    expires_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, member_id, request_id),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id) ON DELETE CASCADE
) STRICT;
CREATE INDEX idempotency_expiry ON idempotency (expires_at);

-- Slowmode: the last accepted message per (channel, member). Read and written by the writer
-- thread inside the message.send transaction, so check-and-update is atomic.
CREATE TABLE slowmode_state (
    community_id BLOB NOT NULL,
    channel_id   BLOB NOT NULL,
    member_id    BLOB NOT NULL,
    last_ms      INTEGER NOT NULL,
    PRIMARY KEY (community_id, channel_id, member_id),
    FOREIGN KEY (community_id, channel_id) REFERENCES channels (community_id, channel_id) ON DELETE CASCADE,
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id) ON DELETE CASCADE
) STRICT;

-- Delivery state per member (ADR-0009). Persisted: the last acknowledged cursors and
-- activity times (written at most every 30 s per member, coalesced by the distributor).
-- Not persisted: the in-flight frame count and the stalled flag. After a restart every member
-- is stalled until its next session, which resyncs from its own cursors; this costs one
-- resync per member and avoids a write per delivered frame.
CREATE TABLE delivery_state (
    community_id     BLOB NOT NULL,
    member_id        BLOB NOT NULL,
    acked_member_seq INTEGER NOT NULL DEFAULT 0,
    acked_channels   BLOB NOT NULL DEFAULT x'',   -- canonical list of (channel_id, channel_seq)
    last_ack_at      INTEGER,
    last_active_at   INTEGER,                     -- last session activity; drives "active" (5 min)
    PRIMARY KEY (community_id, member_id),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id) ON DELETE CASCADE
) STRICT;

-- EXPERIMENTAL (ADR-0010): publishing a channel's public projection to a native SimpleX
-- channel. Only the owner sets `enabled`; the host clears it (with disabled_reason) in the
-- same transaction as any change that makes the channel non-public. No row = never published.
CREATE TABLE public_distribution (
    community_id        BLOB NOT NULL,
    channel_id          BLOB NOT NULL,
    enabled             INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    enabled_by          BLOB NOT NULL,            -- the owner's member id
    enabled_at          INTEGER NOT NULL,
    disabled_reason     TEXT CHECK (disabled_reason IS NULL OR disabled_reason IN ('owner', 'not_public', 'community_unlisted', 'endpoint_lost')),
    simplex_channel_ref TEXT,                     -- local handle of the SimpleX channel endpoint
    chain_seq           INTEGER NOT NULL DEFAULT 0,
    chain_head          BLOB CHECK (chain_head IS NULL OR length(chain_head) = 32),  -- SHA3-256
    checkpoint_seq      INTEGER NOT NULL DEFAULT 0,
    checkpoint_at       INTEGER,
    PRIMARY KEY (community_id, channel_id),
    CHECK (enabled = 0 OR disabled_reason IS NULL),
    FOREIGN KEY (community_id, channel_id) REFERENCES channels (community_id, channel_id) ON DELETE CASCADE,
    FOREIGN KEY (community_id, enabled_by) REFERENCES members (community_id, member_id)
) STRICT;

-- Icon bytes for the descriptor's icon hash (specification `community.icon.get`). One current
-- icon per community; replaced by `community.descriptor.publish`. Eviction: replaced in place.
CREATE TABLE community_icons (
    community_id BLOB PRIMARY KEY REFERENCES communities (community_id) ON DELETE CASCADE,
    icon_hash    BLOB NOT NULL CHECK (length(icon_hash) = 32),   -- SHA3-256, equals the descriptor field
    icon         BLOB NOT NULL CHECK (length(icon) <= 49152)
) STRICT;

-- Experimental (ADR-0010, specification Appendix A): every published PublicEvent, so the host
-- can serve chain segments to members over the control plane and re-publish after a relay
-- change. Eviction: same retention as the channel's messages; rows below the oldest retained
-- checkpoint are deleted.
CREATE TABLE public_events (
    community_id BLOB NOT NULL,
    channel_id   BLOB NOT NULL,
    public_seq   INTEGER NOT NULL CHECK (public_seq >= 1),
    event        BLOB NOT NULL,                   -- canonical PublicEvent bytes (contain prev_hash)
    event_hash   BLOB NOT NULL CHECK (length(event_hash) = 32),
    published_at INTEGER NOT NULL,
    PRIMARY KEY (community_id, channel_id, public_seq),
    FOREIGN KEY (community_id, channel_id) REFERENCES public_distribution (community_id, channel_id) ON DELETE CASCADE
) STRICT;

-- Admission policy (ADR-0016, governance.md). Hot fields are typed columns; the rest of the
-- versioned policy is JSON validated by the engine. One row per community. Whether
-- `membership.request` is open is not stored here: it follows the current descriptor's
-- `admission_summary.mode` (specification §8.9).
CREATE TABLE admission_policy (
    community_id          BLOB PRIMARY KEY REFERENCES communities (community_id) ON DELETE CASCADE,
    rev                   INTEGER NOT NULL CHECK (rev >= 1),
    preset                TEXT NOT NULL CHECK (preset IN ('none', 'low', 'medium', 'high', 'highest', 'custom')),
    requires_approval     INTEGER NOT NULL CHECK (requires_approval IN (0, 1)),
    waiting_period_s      INTEGER NOT NULL CHECK (waiting_period_s >= 0),
    probation_period_s    INTEGER NOT NULL CHECK (probation_period_s >= 0),
    newcomer_restrictions INTEGER NOT NULL,       -- permission bits removed in probation
    invite_creation       TEXT NOT NULL CHECK (invite_creation IN ('permission', 'active', 'moderators')),
    joins_per_hour        INTEGER NOT NULL CHECK (joins_per_hour > 0),          -- community admission cap
    pending_cap           INTEGER NOT NULL CHECK (pending_cap BETWEEN 1 AND 1000),
    pending_ttl_s         INTEGER NOT NULL CHECK (pending_ttl_s BETWEEN 1 AND 2592000),
    revoke_invites_on_ban INTEGER NOT NULL DEFAULT 1 CHECK (revoke_invites_on_ban IN (0, 1)),
    policy                TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(policy)),  -- trust tiers (P1), verification (P2), questions
    updated_at            INTEGER NOT NULL,
    updated_by            BLOB NOT NULL,
    FOREIGN KEY (community_id, updated_by) REFERENCES members (community_id, member_id)
) STRICT;

-- The approval queue: one row per Pending member. The member row exists (state 'pending',
-- bound connection) so the request is authenticated; this row holds what moderators review.
CREATE TABLE membership_requests (
    community_id BLOB NOT NULL,
    member_id    BLOB NOT NULL,
    via_invite   BLOB CHECK (via_invite IS NULL OR length(via_invite) = 16),  -- NULL = membership.request without invite; informational, no FK so purging an invite keeps the request
    answers      TEXT CHECK (answers IS NULL OR length(answers) <= 2000),  -- applicant's answers to policy questions
    created_at   INTEGER NOT NULL,
    expires_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, member_id),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id) ON DELETE CASCADE
) STRICT;
CREATE INDEX membership_requests_expiry ON membership_requests (expires_at);
CREATE INDEX membership_requests_queue ON membership_requests (community_id, created_at);

-- Emergency lockdowns (ADR-0016). At most one active row per community (ended_at IS NULL);
-- "active" also requires expires_at > now. Ended rows are kept as history.
CREATE TABLE lockdowns (
    community_id              BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    lockdown_id               BLOB NOT NULL CHECK (length(lockdown_id) = 16),
    permission_mask           INTEGER NOT NULL,   -- bits removed in step 7c
    pause_joins               INTEGER NOT NULL CHECK (pause_joins IN (0, 1)),
    disable_redemption        INTEGER NOT NULL CHECK (disable_redemption IN (0, 1)),
    force_approval            INTEGER NOT NULL CHECK (force_approval IN (0, 1)),
    restrict_newcomers_s      INTEGER NOT NULL DEFAULT 0 CHECK (restrict_newcomers_s >= 0),
    disable_links             INTEGER NOT NULL CHECK (disable_links IN (0, 1)),
    min_slowmode_s            INTEGER NOT NULL DEFAULT 0 CHECK (min_slowmode_s BETWEEN 0 AND 21600),
    restrict_expensive        INTEGER NOT NULL DEFAULT 0 CHECK (restrict_expensive IN (0, 1)),
    actor_member_id           BLOB NOT NULL,
    actor_top_position        INTEGER,            -- for the disable rule (permissions.md §4.6); NULL = owner (+inf)
    reason                    TEXT CHECK (reason IS NULL OR length(reason) <= 512),
    created_at                INTEGER NOT NULL,
    expires_at                INTEGER NOT NULL,   -- always set; at most 7 days after created/updated
    ended_at                  INTEGER,
    ended_by                  BLOB,
    PRIMARY KEY (community_id, lockdown_id),
    CHECK (expires_at > created_at),
    FOREIGN KEY (community_id, actor_member_id) REFERENCES members (community_id, member_id),
    FOREIGN KEY (community_id, ended_by) REFERENCES members (community_id, member_id)
) STRICT;
CREATE UNIQUE INDEX lockdowns_one_active ON lockdowns (community_id) WHERE ended_at IS NULL;

-- Member reports (ADR-0016). Readable only with MANAGE_REPORTS (permissions.md §4.6).
CREATE TABLE reports (
    community_id       BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    report_id          BLOB NOT NULL CHECK (length(report_id) = 16),
    reporter_member_id BLOB NOT NULL,
    target_kind        TEXT NOT NULL CHECK (target_kind IN ('message', 'member')),
    target_member_id   BLOB NOT NULL,            -- the reported member, or the message's author
    target_message_id  BLOB,
    category           TEXT NOT NULL CHECK (category IN ('spam', 'harassment', 'illegal', 'exploitation', 'rules', 'other')),
    description        TEXT CHECK (description IS NULL OR length(description) <= 2000),
    status             TEXT NOT NULL CHECK (status IN ('open', 'reviewing', 'resolved')),
    reviewer_member_id BLOB,
    outcome            TEXT CHECK (outcome IS NULL OR outcome IN ('action_taken', 'no_action', 'duplicate', 'invalid')),
    resolution_note    TEXT CHECK (resolution_note IS NULL OR length(resolution_note) <= 2048),  -- ≤ 512 scalars
    created_at         INTEGER NOT NULL,
    updated_at         INTEGER NOT NULL,
    closed_at          INTEGER,
    PRIMARY KEY (community_id, report_id),
    CHECK ((target_kind = 'message') = (target_message_id IS NOT NULL)),
    CHECK ((status = 'resolved') = (closed_at IS NOT NULL)),
    CHECK ((status = 'resolved') = (outcome IS NOT NULL)),
    FOREIGN KEY (community_id, reporter_member_id) REFERENCES members (community_id, member_id),
    FOREIGN KEY (community_id, target_member_id) REFERENCES members (community_id, member_id),
    FOREIGN KEY (community_id, reviewer_member_id) REFERENCES members (community_id, member_id)
) STRICT;
CREATE INDEX reports_queue ON reports (community_id, status, created_at);
CREATE INDEX reports_by_reporter ON reports (community_id, reporter_member_id, status);

-- Evidence the reporter explicitly selected. A snapshot of the message content is kept so a
-- later deletion does not destroy evidence; it is bound by the report's retention and never
-- shown to a reviewer who cannot view its channel (redacted).
CREATE TABLE report_evidence (
    community_id     BLOB NOT NULL,
    report_id        BLOB NOT NULL,
    ordinal          INTEGER NOT NULL CHECK (ordinal BETWEEN 0 AND 19), -- at most 20 items
    channel_id       BLOB NOT NULL,
    message_id       BLOB NOT NULL,
    author_member_id BLOB NOT NULL,
    content_snapshot TEXT,                        -- NULL if the message was already deleted
    message_at       INTEGER NOT NULL,
    PRIMARY KEY (community_id, report_id, ordinal),
    FOREIGN KEY (community_id, report_id) REFERENCES reports (community_id, report_id) ON DELETE CASCADE
) STRICT;

-- Admission counters that must survive restarts (see "Rate limits" below). Host-wide table:
-- scope_key is a community_id, invite_id or the host's own id, never served to clients.
CREATE TABLE rate_counters (
    scope        TEXT NOT NULL CHECK (scope IN ('community_create_host', 'admission_community', 'admission_invite', 'membership_request_host', 'report_community')),
    scope_key    BLOB NOT NULL,
    window_start INTEGER NOT NULL,                -- start of the hour or day window
    count        INTEGER NOT NULL CHECK (count >= 0),
    PRIMARY KEY (scope, scope_key, window_start)
) STRICT;

-- Administrative audit log (VIEW_AUDIT_LOG). `changes` holds the changed fields as
-- {"field": [old, new]}; it never holds message content or invitation secrets.
-- `actor_member_id` is NULL exactly when the host itself acted (a timer): `lockdown.expire`
-- always, and `membership.probation_end` and `membership.restore` when a timer ended the
-- probation or the suspension. A member never stands in for the host.
CREATE TABLE audit_log (
    seq             INTEGER PRIMARY KEY AUTOINCREMENT,   -- internal order; never sent
    audit_id        BLOB NOT NULL CHECK (length(audit_id) = 16),  -- the spec's AuditId
    community_id    BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    actor_member_id BLOB CHECK (actor_member_id IS NULL OR length(actor_member_id) = 16),  -- NULL = the host
    action          TEXT NOT NULL,                -- e.g. 'member.ban', 'role.update'
    target_kind     TEXT NOT NULL CHECK (target_kind IN ('community', 'channel', 'role', 'member', 'message', 'invite', 'admission_policy', 'lockdown', 'report', 'public_distribution')),
    target_id       BLOB,
    channel_id      BLOB,                         -- lets the listing hide entries about hidden channels
    reason          TEXT CHECK (reason IS NULL OR length(reason) <= 512),
    changes         TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(changes)),
    created_at      INTEGER NOT NULL,
    UNIQUE (community_id, audit_id),
    CHECK (actor_member_id IS NOT NULL OR action IN ('lockdown.expire', 'membership.probation_end', 'membership.restore')),
    CHECK (action != 'lockdown.expire' OR actor_member_id IS NULL),
    FOREIGN KEY (community_id, actor_member_id) REFERENCES members (community_id, member_id)
) STRICT;
CREATE INDEX audit_by_community ON audit_log (community_id, seq);
