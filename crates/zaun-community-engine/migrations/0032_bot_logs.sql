-- Installed bots' recent log entries for the owner (specification §8.13 `bot.logs`): the
-- bot's own `log.write` lines and the host's notes about it (crashes, restarts, refusals,
-- rate limits, slow handlers). Operational and host-local: never exported, gone with the bot
-- (the cascade) and with the community. The engine keeps at most 1 000 entries and 24 hours
-- per bot. `seq` is the paging cursor.
CREATE TABLE bot_logs (
    seq          INTEGER PRIMARY KEY AUTOINCREMENT,
    community_id BLOB NOT NULL,
    bot_id       BLOB NOT NULL,
    at           INTEGER NOT NULL,
    level        INTEGER NOT NULL CHECK (level BETWEEN 0 AND 4),
    source       TEXT NOT NULL CHECK (source IN ('bot', 'host')),
    kind         TEXT CHECK ((source = 'bot') = (kind IS NULL)),
    text         TEXT NOT NULL CHECK (length(CAST(text AS BLOB)) <= 1024),
    FOREIGN KEY (community_id, bot_id) REFERENCES bots (community_id, bot_id) ON DELETE CASCADE
) STRICT;
CREATE INDEX bot_logs_by_bot ON bot_logs (community_id, bot_id, seq);
CREATE INDEX bot_logs_by_time ON bot_logs (at);
