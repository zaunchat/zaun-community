-- Who sees typing in a channel (specification §8.2, §10.5): `named` (the members typing),
-- `anonymous` (only how many, capped at 3) or `off` (no typing signals at all).

ALTER TABLE channels ADD COLUMN typing TEXT NOT NULL DEFAULT 'named'
    CHECK (typing IN ('named', 'anonymous', 'off'));
