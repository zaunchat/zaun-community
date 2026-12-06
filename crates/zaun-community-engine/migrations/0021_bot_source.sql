-- Where each bot's running package came from (`BotCard.source`): the registry whose signed
-- catalog listed it, as the host decided from the key that verified that catalog. The engine
-- only stores what the host decided; it never derives a kind. All columns are nullable: rows
-- from before this migration have no source, and their cards carry none. `pending_source_*`
-- is the source of an update waiting in `pending_approval`; it applies when the update runs.
ALTER TABLE bots ADD COLUMN source_kind TEXT
    CHECK (source_kind IS NULL OR length(source_kind) BETWEEN 1 AND 32);
ALTER TABLE bots ADD COLUMN source_registry_id BLOB
    CHECK (source_registry_id IS NULL OR length(source_registry_id) = 32);
ALTER TABLE bots ADD COLUMN source_registry_name TEXT
    CHECK (source_registry_name IS NULL OR length(source_registry_name) BETWEEN 1 AND 64);
ALTER TABLE bots ADD COLUMN pending_source_kind TEXT
    CHECK (pending_source_kind IS NULL OR length(pending_source_kind) BETWEEN 1 AND 32);
ALTER TABLE bots ADD COLUMN pending_source_registry_id BLOB
    CHECK (pending_source_registry_id IS NULL OR length(pending_source_registry_id) = 32);
ALTER TABLE bots ADD COLUMN pending_source_registry_name TEXT
    CHECK (pending_source_registry_name IS NULL OR length(pending_source_registry_name) BETWEEN 1 AND 64);
