ALTER TABLE meeting ADD COLUMN manager TEXT REFERENCES department(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED;
UPDATE meeting AS m SET manager=(
    SELECT c.department FROM section s JOIN course c ON c.code=s.course WHERE s.code=m.owner
) WHERE 1 < (
    SELECT count(DISTINCT c.department) FROM section_meeting x
    JOIN section s ON s.code=x.listing JOIN course c ON c.code=s.course
    WHERE x.meeting=m.code
);
