-- USE_APPLICATION_COMMANDS (bit 27, 134217728) came with bots (0006) and is on @everyone in
-- every community created since. Communities created before never got it, so every member
-- but the owner was refused bot commands. Add it to their @everyone, except where an owner
-- has since taken it off (a role.update whose old value had the bit).
UPDATE roles SET permissions = permissions | 134217728
WHERE role_id = zeroblob(16)
  AND permissions & 134217728 = 0
  AND NOT EXISTS (
      SELECT 1 FROM audit_log a
      WHERE a.community_id = roles.community_id
        AND a.action = 'role.update'
        AND a.target_id = zeroblob(16)
        AND CAST(json_extract(a.changes, '$.permissions[0]') AS INTEGER) & 134217728 != 0
  );
