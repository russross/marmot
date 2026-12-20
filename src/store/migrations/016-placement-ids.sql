ALTER TABLE assignment ADD COLUMN meeting_id INTEGER CHECK(meeting_id>0);
ALTER TABLE assignment ADD COLUMN join_id INTEGER CHECK(join_id IS NULL OR (join_id>0 AND meeting_id IS NULL));
UPDATE assignment AS a SET
    meeting_id = (SELECT CASE WHEN j.id IS NULL THEN m.meeting_id END
                  FROM section_meeting m LEFT JOIN meeting_join j ON j.schedule=m.code
                  WHERE m.code=a.section AND (j.id IS NOT NULL OR EXISTS (
                      SELECT 1 FROM meeting_join_member member WHERE member.meeting_id=m.meeting_id AND member.contained=1
                  ) OR NOT EXISTS (
                      SELECT 1 FROM meeting_join_member member WHERE member.meeting_id=m.meeting_id
                  ))),
    join_id = (SELECT id FROM meeting_join WHERE schedule=a.section);
CREATE UNIQUE INDEX assignment_member ON assignment(meeting_id);
CREATE UNIQUE INDEX assignment_join ON assignment(join_id);
