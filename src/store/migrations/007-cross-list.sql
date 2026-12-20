ALTER TABLE meeting ADD COLUMN cross_listed INTEGER NOT NULL DEFAULT 0 CHECK(cross_listed IN (0,1));
CREATE TEMP TABLE cross_review (
    mismatches INTEGER CONSTRAINT cross_listing_requires_review CHECK(mismatches=0)
);
INSERT INTO cross_review SELECT count(*) FROM section a
WHERE a.primary_section IS NOT NULL AND (
    (SELECT count(*) FROM section_meeting WHERE listing=a.primary_section) <> 1
    OR EXISTS (SELECT 1 FROM section_meeting WHERE listing=a.code)
    OR EXISTS (SELECT 1 FROM section_faculty WHERE section=a.code)
    OR NOT EXISTS (SELECT 1 FROM section_meeting x WHERE x.listing=a.primary_section
        AND x.code=x.meeting AND x.explicit_attendance=0
        AND (SELECT count(*) FROM section_meeting y WHERE x.meeting=y.meeting)=1)
);
DROP TABLE cross_review;
UPDATE meeting SET cross_listed=1 WHERE owner IN (SELECT primary_section FROM section);
INSERT INTO section_faculty(section,target,allocation)
SELECT a.code,f.target,NULL FROM section a JOIN section_faculty f ON f.section=a.primary_section;
INSERT INTO section_meeting(code,listing,number,meeting,explicit_attendance,contact,within_section,curriculum,matching,reason)
SELECT a.code||'.'||x.number,a.code,x.number,x.meeting,0,x.contact,x.within_section,x.curriculum,x.matching,'Cross-listing'
FROM section a JOIN section_meeting x ON x.listing=a.primary_section;
INSERT INTO authorization_resource(kind,name)
SELECT 'record','section_meeting/'||x.code FROM section_meeting x JOIN section a ON x.listing=a.code
WHERE a.primary_section IS NOT NULL;
UPDATE section SET workload_credits=0,unscheduled=0,primary_section=NULL WHERE primary_section IS NOT NULL;
