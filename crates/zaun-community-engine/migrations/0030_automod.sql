-- AutoMod (specification §8.17): a community's rules, which the host checks members'
-- messages, display names and statuses against. At most 10 per community (the engine's
-- limit). The trigger, actions and exempt lists are the rule's wire JSON.
CREATE TABLE automod_rules (
    community_id    BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    rule_id         BLOB NOT NULL CHECK (length(rule_id) = 16),
    name            TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    enabled         INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    trigger_kind    TEXT NOT NULL
        CHECK (trigger_kind IN ('keyword', 'mention_spam', 'links', 'member_profile')),
    trigger         TEXT NOT NULL CHECK (json_valid(trigger)),
    actions         TEXT NOT NULL CHECK (json_valid(actions)),
    exempt_roles    TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(exempt_roles)),
    exempt_channels TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(exempt_channels)),
    creator_id      BLOB NOT NULL CHECK (length(creator_id) = 16),
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    PRIMARY KEY (community_id, rule_id)
) STRICT;

-- Each change to a community's rules takes the next revision here, in its own transaction;
-- the engine's compiled rules are keyed on it, so a rolled-back change never leaves them
-- stale. Host-local: an import starts with none (revision 0).
CREATE TABLE automod_revisions (
    community_id BLOB PRIMARY KEY REFERENCES communities (community_id) ON DELETE CASCADE,
    rev          INTEGER NOT NULL CHECK (rev >= 0)
) STRICT;

-- Rule changes are audited with the target kind `automod_rule`; `audit_log`'s CHECK lists
-- target kinds, so it is rebuilt as in 0024.
CREATE TABLE audit_log_next (
    seq             INTEGER PRIMARY KEY AUTOINCREMENT,   -- internal order; never sent
    audit_id        BLOB NOT NULL CHECK (length(audit_id) = 16),  -- the spec's AuditId
    community_id    BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    actor_member_id BLOB CHECK (actor_member_id IS NULL OR length(actor_member_id) = 16),  -- NULL = the host
    action          TEXT NOT NULL,                -- e.g. 'member.ban', 'role.update'
    target_kind     TEXT NOT NULL CHECK (target_kind IN ('community', 'channel', 'role', 'member', 'message', 'invite', 'admission_policy', 'lockdown', 'report', 'public_distribution', 'expression', 'automod_rule')),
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
