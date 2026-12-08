-- Per-command permission overrides (specification §8.14 "Command permissions"): one row per
-- command that has overrides, and one per bot for its defaults, which apply to every command
-- of the bot without overrides of its own. `command_id` is X'' for the bot-wide row (a primary
-- key column cannot be NULL usefully). Keyed by the command's id, not tied to `app_commands`:
-- `command.set` rewrites those rows on every bot start and names keep their ids, so overrides
-- survive it; the engine drops the rows of commands a new list no longer has. `overrides` is
-- the JSON list of `{kind, id, allow}`.
CREATE TABLE command_permissions (
    community_id BLOB NOT NULL,
    bot_id       BLOB NOT NULL,
    command_id   BLOB NOT NULL CHECK (length(command_id) IN (0, 16)),
    overrides    TEXT NOT NULL CHECK (json_valid(overrides) AND json_type(overrides) = 'array'),
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, bot_id, command_id),
    FOREIGN KEY (community_id, bot_id) REFERENCES bots (community_id, bot_id) ON DELETE CASCADE
) STRICT;
