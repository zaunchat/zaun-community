-- The host's own rate-limit alerts (specification §12 "Rate limits") are audited with no
-- actor: `ratelimit.raid` (a join flood) and `ratelimit.cooldown` (a member who kept sending
-- past its limits). `audit_log`'s CHECK lists the actions the host may record by itself, so
-- it is rebuilt as in 0030.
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
        'bot.configure', 'bot.crashed', 'ratelimit.raid', 'ratelimit.cooldown')),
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
