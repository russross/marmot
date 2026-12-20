CREATE TEMP TABLE section_review (
    mismatches INTEGER CONSTRAINT section_owner_requires_review CHECK(mismatches=0)
);
INSERT INTO section_review SELECT count(*) FROM section s LEFT JOIN course c ON s.course=c.code
WHERE s.department IS NOT c.department;
DROP TABLE section_review;
ALTER TABLE section DROP COLUMN department;
