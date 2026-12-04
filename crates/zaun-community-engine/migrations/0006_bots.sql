-- Bots inside the host (ADR-0019, specification §8.13, §8.14).

-- A bot is a member: `bot_id` marks it (NULL for people).
ALTER TABLE members ADD COLUMN bot_id BLOB CHECK (bot_id IS NULL OR length(bot_id) = 16);
CREATE UNIQUE INDEX members_by_bot ON members (community_id, bot_id) WHERE bot_id IS NOT NULL;

-- A bot's managed role (permissions.md §2.1): only that bot holds it, bits change only by bot.grant.
ALTER TABLE roles ADD COLUMN managed_by BLOB CHECK (managed_by IS NULL OR length(managed_by) = 16);

-- Message flags as the protocol defines them (§8.14), separate from the host's own `flags`;
-- components and the interaction a reply answers, as JSON. All cleared with the content.
ALTER TABLE messages ADD COLUMN wire_flags INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN components TEXT CHECK (components IS NULL OR content IS NOT NULL);
ALTER TABLE messages ADD COLUMN interaction_metadata TEXT;

-- Package bytes by SHA3-256 of the whole `.zbot` file, kept for the running, previous and
-- waiting version. Per community, so a bundle carries its bots' packages.
CREATE TABLE bot_packages (
    community_id BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    sha3         BLOB NOT NULL CHECK (length(sha3) = 32),
    bytes        BLOB NOT NULL,
    created_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, sha3)
) STRICT;

CREATE TABLE bots (
    community_id   BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    bot_id         BLOB NOT NULL CHECK (length(bot_id) = 16),
    member_id      BLOB NOT NULL,
    role_id        BLOB,                          -- the managed role; NULL for an external bot
    kind           TEXT NOT NULL CHECK (kind IN ('hosted', 'external')),
    app_id         TEXT NOT NULL,
    name           TEXT NOT NULL,
    description    TEXT,
    version        TEXT NOT NULL,
    publisher      BLOB CHECK (publisher IS NULL OR length(publisher) = 32),
    signed         INTEGER NOT NULL CHECK (signed IN (0, 1)),
    package_sha3   BLOB,
    previous_sha3  BLOB,                          -- rollback
    pending_sha3   BLOB,                          -- an update waiting for grants
    manifest       TEXT,                          -- the running version's manifest JSON
    pending_manifest TEXT,                        -- the waiting update's manifest JSON
    grants         TEXT NOT NULL,                 -- effective grants JSON (capabilities; bits on the role)
    state          TEXT NOT NULL CHECK (state IN ('enabled', 'disabled', 'pending_approval', 'crashed')),
    installed_at   INTEGER NOT NULL,
    installed_by   BLOB CHECK (installed_by IS NULL OR length(installed_by) = 16),
    updated_at     INTEGER NOT NULL,
    granted_at     INTEGER NOT NULL,
    PRIMARY KEY (community_id, bot_id),
    UNIQUE (community_id, app_id),
    UNIQUE (community_id, member_id),
    CHECK ((kind = 'hosted') = (package_sha3 IS NOT NULL)),
    FOREIGN KEY (community_id, member_id) REFERENCES members (community_id, member_id),
    FOREIGN KEY (community_id, package_sha3) REFERENCES bot_packages (community_id, sha3),
    FOREIGN KEY (community_id, previous_sha3) REFERENCES bot_packages (community_id, sha3),
    FOREIGN KEY (community_id, pending_sha3) REFERENCES bot_packages (community_id, sha3)
) STRICT;
CREATE INDEX bots_by_id ON bots (bot_id);

-- Application commands; `body` is the command JSON without ids (§8.14).
CREATE TABLE app_commands (
    community_id BLOB NOT NULL,
    bot_id       BLOB NOT NULL,
    command_id   BLOB NOT NULL CHECK (length(command_id) = 16),
    kind         INTEGER NOT NULL CHECK (kind IN (1, 2, 3)),
    name         TEXT NOT NULL,
    body         TEXT NOT NULL,
    PRIMARY KEY (community_id, command_id),
    UNIQUE (community_id, bot_id, kind, name),
    FOREIGN KEY (community_id, bot_id) REFERENCES bots (community_id, bot_id) ON DELETE CASCADE
) STRICT;

-- Interactions for their 15-minute life (§8.14); never exported.
CREATE TABLE interactions (
    community_id     BLOB NOT NULL,
    interaction_id   BLOB NOT NULL CHECK (length(interaction_id) = 16),
    bot_id           BLOB NOT NULL,
    invoker_id       BLOB NOT NULL,
    channel_id       BLOB NOT NULL,
    kind             INTEGER NOT NULL CHECK (kind BETWEEN 2 AND 5),
    name             TEXT,                        -- the command's name, for metadata
    message_id       BLOB,                        -- type 3: the component's message
    state            TEXT NOT NULL CHECK (state IN ('waiting', 'deferred', 'answered', 'failed')),
    answer_by        INTEGER NOT NULL,            -- created + 3 s
    expires_at       INTEGER NOT NULL,            -- created + 15 min
    original_id      BLOB,                        -- the channel message of the response
    ephemeral        INTEGER NOT NULL DEFAULT 0 CHECK (ephemeral IN (0, 1)),
    followups        INTEGER NOT NULL DEFAULT 0,
    modal            TEXT,                        -- an open modal (type 9 answer), until submitted
    ephemeral_message TEXT,                       -- the ephemeral original response (message JSON)
    PRIMARY KEY (community_id, interaction_id),
    FOREIGN KEY (community_id, bot_id) REFERENCES bots (community_id, bot_id) ON DELETE CASCADE
) STRICT;
CREATE INDEX interactions_waiting ON interactions (answer_by) WHERE state = 'waiting';
CREATE INDEX interactions_expiry ON interactions (expires_at);
