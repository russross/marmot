-- New tables are created by the current schema inside this same transaction.
ALTER TABLE building ADD COLUMN display_name TEXT;
ALTER TABLE conflict_group ADD COLUMN description TEXT;
ALTER TABLE faculty ADD COLUMN planned INTEGER CHECK(planned IN (0,1));
ALTER TABLE course ADD COLUMN planned INTEGER CHECK(planned IN (0,1));
ALTER TABLE course ADD COLUMN requested_sections INTEGER CHECK(requested_sections BETWEEN 0 AND 4294967295);
ALTER TABLE section ADD COLUMN enrollment_term TEXT;
ALTER TABLE section ADD COLUMN historical_enrollment INTEGER CHECK(historical_enrollment BETWEEN 0 AND 4294967295 AND (historical_enrollment IS NULL) = (enrollment_term IS NULL));
