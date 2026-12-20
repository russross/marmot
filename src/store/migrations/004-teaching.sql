ALTER TABLE section_faculty ADD COLUMN allocation REAL CHECK(allocation >= 0);
UPDATE authorization_schema SET version=9 WHERE version=8;
