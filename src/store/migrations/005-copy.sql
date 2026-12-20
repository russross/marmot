INSERT INTO anti_conflict SELECT department, program, name, section, priority FROM old_rule JOIN reviewed_rule USING(section);
INSERT INTO anti_conflict_course SELECT department, program, name, target FROM old_rule_course JOIN reviewed_rule USING(section);
INSERT INTO anti_conflict_section SELECT department, program, name, target FROM old_rule_section JOIN reviewed_rule USING(section);
DELETE FROM authorization_resource WHERE kind='record' AND name GLOB 'anti_conflict/*';
INSERT INTO authorization_resource(kind,name)
SELECT 'record', 'anti_conflict/' || department || '%00' || program || '%00' || name FROM reviewed_rule;
DROP TABLE old_rule_course;
DROP TABLE old_rule_section;
DROP TABLE old_rule;
DROP TABLE reviewed_rule;
DROP TABLE migration_review;
