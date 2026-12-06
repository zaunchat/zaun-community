-- The `expires_at` of the delegation this host operates a community under (specification
-- §4.2 field 9), ms since the Unix epoch; NULL when it never expires. Copied from the verified
-- delegation whenever the row's delegation changes, so every command can check it (§4.3
-- rule 4) without decoding the delegation. Existing rows are filled in by the migration's
-- backfill (`db/backfill.rs`), which decodes their stored delegation.

ALTER TABLE communities ADD COLUMN delegation_expires_at INTEGER
    CHECK (delegation_expires_at IS NULL OR delegation_expires_at >= 0);
