-- Keep each previously shared component independently editable on separation.
-- Exceptions, staff additions and management remain on the joint activity.
CREATE TEMP TABLE copied_component AS
SELECT x.code, x.listing, x.number, x.meeting
FROM section_meeting x LEFT JOIN meeting m ON m.code=x.code
WHERE m.code IS NULL;
INSERT INTO meeting(code,owner,number,requires_room,display_only,contact_hours,schedule_type,reason)
SELECT x.code,x.listing,x.number,m.requires_room,0,m.contact_hours,m.schedule_type,''
FROM copied_component x JOIN meeting m ON m.code=x.meeting;
INSERT INTO meeting_room(code,target)
SELECT x.code,o.target FROM copied_component x JOIN meeting_room o ON o.code=x.meeting;
INSERT INTO meeting_slot(code,target)
SELECT x.code,o.target FROM copied_component x JOIN meeting_slot o ON o.code=x.meeting;
INSERT INTO meeting_room_tag(code,target)
SELECT x.code,o.target FROM copied_component x JOIN meeting_room_tag o ON o.code=x.meeting;
INSERT INTO meeting_slot_tag(code,target)
SELECT x.code,o.target FROM copied_component x JOIN meeting_slot_tag o ON o.code=x.meeting;
INSERT INTO authorization_resource(kind,name)
SELECT 'record','meeting/'||code FROM copied_component;
DROP TABLE copied_component;
