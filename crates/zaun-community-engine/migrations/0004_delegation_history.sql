-- Every host delegation this host accepted (ADR-0013). `communities` keeps only the current
-- one, so after a hand-off the delegation this host operated under would be lost; an export
-- carries this table so the importer can check that the exporting host was delegated by the
-- community's root.

CREATE TABLE community_delegation_history (
    community_id   BLOB NOT NULL REFERENCES communities (community_id) ON DELETE CASCADE,
    epoch          INTEGER NOT NULL CHECK (epoch >= 0),
    delegation     BLOB NOT NULL,                 -- canonical bytes, as verified
    delegation_sig BLOB NOT NULL,
    received_at    INTEGER NOT NULL,
    PRIMARY KEY (community_id, epoch)
) STRICT;

INSERT INTO community_delegation_history (community_id, epoch, delegation, delegation_sig, received_at)
    SELECT community_id, delegation_epoch, delegation, delegation_sig, created_at FROM communities;
