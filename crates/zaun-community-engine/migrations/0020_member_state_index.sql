-- The members of a community in some states (`repo::member_state::ids_in`: audiences,
-- visibility captures) are read from the index alone: it now carries `member_id`, so a
-- lookup by state never reads the ~2 KB member rows. Same name, same leading columns.

DROP INDEX members_by_state;
CREATE INDEX members_by_state ON members (community_id, state, member_id);
