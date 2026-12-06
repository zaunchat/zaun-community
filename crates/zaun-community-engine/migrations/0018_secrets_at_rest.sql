-- Secrets at rest (schema.md "host.db never carries the key"). A hosted bot's member secret
-- (0007) and the values of its settings (0012) are sealed with XChaCha20-Poly1305 under a key
-- derived from host.key (db/secrets.rs), bound to their community, bot, column and key.
-- SQL cannot seal (it has no key), so these columns arrive empty: the engine seals every
-- plaintext row when it opens the database, and the plaintext columns stay NULL afterwards.
-- A sealed value is 0x01 ‖ nonce[24] ‖ ciphertext ‖ tag[16].
ALTER TABLE bots ADD COLUMN member_secret_sealed BLOB
    CHECK (member_secret_sealed IS NULL OR length(member_secret_sealed) = 105);

-- `value` becomes nullable: rebuilt (nothing refers to bot_config, so no row elsewhere moves).
CREATE TABLE bot_config_sealed (
    community_id BLOB NOT NULL,
    bot_id       BLOB NOT NULL,
    key          TEXT NOT NULL CHECK (length(key) BETWEEN 1 AND 64),
    -- plaintext, only between this migration (or an import) and the seal that follows it
    value        TEXT CHECK (value IS NULL OR length(CAST(value AS BLOB)) <= 4096),
    sealed       BLOB CHECK (sealed IS NULL OR length(sealed) BETWEEN 41 AND 4137),
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (community_id, bot_id, key),
    CHECK ((value IS NULL) <> (sealed IS NULL)),
    FOREIGN KEY (community_id, bot_id) REFERENCES bots (community_id, bot_id) ON DELETE CASCADE
) STRICT;
INSERT INTO bot_config_sealed (community_id, bot_id, key, value, updated_at)
    SELECT community_id, bot_id, key, value, updated_at FROM bot_config;
DROP TABLE bot_config;
ALTER TABLE bot_config_sealed RENAME TO bot_config;
