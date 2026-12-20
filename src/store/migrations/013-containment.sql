ALTER TABLE section_meeting ADD COLUMN contained INTEGER NOT NULL DEFAULT 0 CHECK(contained IN (0,1));
