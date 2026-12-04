-- Values of the settings a bot declares in its manifest's `config` (zaun:bot 0.2.0), set by
-- the owner (`bot.configure`) or the operator (`zaun-host bot config`). Keys a newer version
-- no longer declares are dropped on update. Secret values are kept like the bot's member
-- secret: in this file only, exported only inside the bundle's encryption.
CREATE TABLE bot_config (
    community_id BLOB NOT NULL,
    bot_id       BLOB NOT NULL,
    key          TEXT NOT NULL CHECK (length(key) BETWEEN 1 AND 64),
    value        TEXT NOT NULL CHECK (length(CAST(value AS BLOB)) <= 4096),
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, bot_id, key),
    FOREIGN KEY (community_id, bot_id) REFERENCES bots (community_id, bot_id) ON DELETE CASCADE
) STRICT;
