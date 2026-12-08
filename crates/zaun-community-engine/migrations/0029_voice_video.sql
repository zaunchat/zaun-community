-- Camera video and screen share in voice channels (specification §8.12): a stay records
-- whether the member sends either (`voice.update`), and `STREAM` (bit 34, 17179869184) is
-- what allows them. New communities have it on @everyone; this gives it to the @everyone of
-- every existing one, except where an owner has since taken it off (a role.update whose old
-- value had the bit), as 0011 did for USE_APPLICATION_COMMANDS. Media never touches the host.

ALTER TABLE voice_participants ADD COLUMN self_video INTEGER NOT NULL DEFAULT 0
    CHECK (self_video IN (0, 1));
ALTER TABLE voice_participants ADD COLUMN self_stream INTEGER NOT NULL DEFAULT 0
    CHECK (self_stream IN (0, 1));

UPDATE roles SET permissions = permissions | 17179869184
WHERE role_id = zeroblob(16)
  AND permissions & 17179869184 = 0
  AND NOT EXISTS (
      SELECT 1 FROM audit_log a
      WHERE a.community_id = roles.community_id
        AND a.action = 'role.update'
        AND a.target_id = zeroblob(16)
        AND CAST(json_extract(a.changes, '$.permissions[0]') AS INTEGER) & 17179869184 != 0
  );
