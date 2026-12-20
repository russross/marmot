CREATE TABLE meeting_join_new (
    id INTEGER PRIMARY KEY CHECK(id>0),
    schedule_id INTEGER NOT NULL UNIQUE REFERENCES section_meeting(meeting_id) DEFERRABLE INITIALLY DEFERRED,
    manager TEXT REFERENCES department(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    cross_listed INTEGER NOT NULL CHECK(cross_listed IN (0,1))
) STRICT;
INSERT INTO meeting_join_new (id,schedule_id,manager,cross_listed)
SELECT j.id,(SELECT m.meeting_id FROM section_meeting m WHERE m.code=j.schedule),j.manager,j.cross_listed
FROM meeting_join j;
CREATE TABLE meeting_join_member_new (
    meeting_id INTEGER PRIMARY KEY REFERENCES section_meeting(meeting_id) ON DELETE CASCADE,
    join_id INTEGER NOT NULL REFERENCES meeting_join_new(id) ON DELETE CASCADE,
    contained INTEGER NOT NULL CHECK(contained IN (0,1))
) STRICT;
INSERT INTO meeting_join_member_new SELECT * FROM meeting_join_member;
DROP TABLE meeting_join_member;
DROP TABLE meeting_join;
ALTER TABLE meeting_join_new RENAME TO meeting_join;
ALTER TABLE meeting_join_member_new RENAME TO meeting_join_member;
CREATE VIEW meeting_join_schedule AS
SELECT j.id,m.code AS schedule,j.manager,j.cross_listed
FROM meeting_join j JOIN section_meeting m ON m.meeting_id=j.schedule_id;
