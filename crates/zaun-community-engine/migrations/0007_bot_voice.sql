-- Hosted bots in voice channels (ADR-0020). A voice participant signs its key package and
-- sender keys with its member key (ADR-0018), so the host keeps a hosted bot's member secret
-- (64 bytes, the composite encoding) instead of discarding it. Bots installed before this
-- migration have none and cannot join voice until reinstalled.
ALTER TABLE bots ADD COLUMN member_secret BLOB
    CHECK (member_secret IS NULL OR length(member_secret) = 64);
