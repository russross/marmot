ALTER TABLE section_meeting ADD COLUMN meeting_id INTEGER CHECK(meeting_id>0);
ALTER TABLE meeting ADD COLUMN join_id INTEGER CHECK(join_id>0);
WITH numbered AS (SELECT code,row_number() OVER (ORDER BY code) AS id FROM section_meeting)
UPDATE section_meeting SET meeting_id=numbered.id FROM numbered WHERE numbered.code=section_meeting.code;
WITH numbered AS (SELECT meeting AS code,row_number() OVER (ORDER BY meeting) AS id
    FROM section_meeting GROUP BY meeting HAVING count(*)>1)
UPDATE meeting SET join_id=numbered.id FROM numbered WHERE numbered.code=meeting.code;
CREATE TABLE meeting_sequence (
    kind TEXT PRIMARY KEY CHECK(kind IN ('meeting','join')),
    high INTEGER NOT NULL CHECK(high>=0)
) STRICT, WITHOUT ROWID;
INSERT INTO meeting_sequence SELECT 'meeting',coalesce(max(meeting_id),0) FROM section_meeting;
INSERT INTO meeting_sequence SELECT 'join',coalesce(max(join_id),0) FROM meeting;
