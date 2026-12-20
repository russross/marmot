CREATE UNIQUE INDEX IF NOT EXISTS stable_member ON section_meeting(meeting_id);
CREATE TABLE meeting_join_member (
    meeting_id INTEGER PRIMARY KEY REFERENCES section_meeting(meeting_id) ON DELETE CASCADE,
    join_id INTEGER NOT NULL REFERENCES meeting_join(id) ON DELETE CASCADE,
    contained INTEGER NOT NULL CHECK(contained IN (0,1))
) STRICT;
INSERT INTO meeting_join_member (meeting_id,join_id,contained)
SELECT m.meeting_id,j.id,m.contained FROM section_meeting m JOIN meeting_join j ON j.schedule=m.meeting;
ALTER TABLE section_meeting DROP COLUMN meeting;
ALTER TABLE section_meeting DROP COLUMN contained;
