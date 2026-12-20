CREATE TABLE meeting_join (
    id INTEGER PRIMARY KEY CHECK(id>0),
    schedule TEXT NOT NULL UNIQUE REFERENCES meeting(code) ON UPDATE CASCADE ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    manager TEXT REFERENCES department(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    cross_listed INTEGER NOT NULL CHECK(cross_listed IN (0,1))
) STRICT;
INSERT INTO meeting_join (id,schedule,manager,cross_listed)
SELECT join_id,code,manager,cross_listed FROM meeting WHERE join_id IS NOT NULL;

DROP INDEX IF EXISTS stable_join;
ALTER TABLE meeting DROP COLUMN join_id;
ALTER TABLE meeting DROP COLUMN cross_listed;
UPDATE meeting SET manager=NULL WHERE code IN (SELECT schedule FROM meeting_join);
