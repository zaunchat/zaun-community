-- Why a closing connection's member was removed (specification §6.1): the `member.removed`
-- reason as its JSON (`{"t":"kicked"}`, `{"t":"banned"}`, ...), NULL for any other closing
-- connection. Such a connection is kept until its client says `session.hello` again (or
-- seven days pass), so a member removed while away hears why on its return.

ALTER TABLE connections ADD COLUMN removed TEXT CHECK (removed IS NULL OR state = 'closing');
