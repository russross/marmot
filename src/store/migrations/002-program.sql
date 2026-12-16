ALTER TABLE scheduling_grant ADD COLUMN program_subject TEXT CHECK(program_subject IS NULL OR scope='record');
ALTER TABLE scheduling_restriction ADD COLUMN program_subject TEXT CHECK(program_subject IS NULL OR scope='record');
UPDATE authorization_schema SET version=8 WHERE version=7;
