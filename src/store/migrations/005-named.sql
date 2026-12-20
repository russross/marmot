-- The approved mapping applies only to the inventoried Fall 2027 rule.
CREATE TEMP TABLE reviewed_rule (
    section TEXT PRIMARY KEY,
    department TEXT NOT NULL, program TEXT NOT NULL, name TEXT NOT NULL
);
INSERT INTO reviewed_rule
SELECT 'CS 1030-01', 'Computing', 'Computer Science', 'CS 1030 and CS 1400 overlap'
FROM term_calendar WHERE name='Fall 2027'
AND EXISTS (SELECT 1 FROM anti_conflict WHERE section='CS 1030-01' AND priority=5)
AND EXISTS (SELECT 1 FROM anti_conflict_course WHERE section='CS 1030-01' AND target='CS 1400')
AND NOT EXISTS (SELECT 1 FROM anti_conflict_course WHERE section='CS 1030-01' AND target<>'CS 1400')
AND NOT EXISTS (SELECT 1 FROM anti_conflict_section WHERE section='CS 1030-01');

CREATE TEMP TABLE migration_review (
    missing INTEGER CONSTRAINT anti_conflicts_require_reviewed_mapping CHECK(missing=0)
);
INSERT INTO migration_review SELECT count(*) FROM anti_conflict
WHERE section NOT IN (SELECT section FROM reviewed_rule);
INSERT INTO migration_review SELECT count(*) FROM scheduling_grant WHERE resource GLOB 'anti_conflict/*';
INSERT INTO migration_review SELECT count(*) FROM scheduling_restriction WHERE resource GLOB 'anti_conflict/*';

ALTER TABLE anti_conflict RENAME TO old_rule;
ALTER TABLE anti_conflict_course RENAME TO old_rule_course;
ALTER TABLE anti_conflict_section RENAME TO old_rule_section;
