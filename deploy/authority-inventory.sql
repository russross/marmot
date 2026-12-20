-- Run with sqlite3 -readonly -bail on a private copy of a storage 3 backup.
-- This report contains account identifiers. Keep it with the private backup.
PRAGMA query_only = ON;
BEGIN;
PRAGMA integrity_check;
PRAGMA foreign_key_check;
PRAGMA user_version;
SELECT version AS authorization_schema FROM authorization_schema;
SELECT account AS administrator FROM college_administrator ORDER BY account;
SELECT (SELECT count(*) FROM account) AS accounts,
       (SELECT count(*) FROM password_self_service) AS password_grants,
       (SELECT count(*) FROM scheduling_grant) AS grants,
       (SELECT count(*) FROM scheduling_restriction) AS restrictions,
       (SELECT count(*) FROM dependent_grant) AS session_bindings,
       (SELECT count(*) FROM submission_event) AS submissions;
SELECT (SELECT count(*) FROM section) AS sections,
       (SELECT count(*) FROM section_faculty) AS teaching_edges,
       (SELECT count(*) FROM meeting) AS meetings,
       (SELECT count(*) FROM section_meeting) AS memberships,
       (SELECT count(*) FROM assignment) AS placements;
SELECT s.code AS ownership_conflict, s.department AS listing_department, c.department AS course_department
FROM section s JOIN course c ON s.course = c.code
WHERE s.department <> c.department ORDER BY s.code;
SELECT code AS alias, primary_section, workload_credits
FROM section WHERE primary_section IS NOT NULL ORDER BY code;
SELECT section AS needs_program_and_name, priority FROM anti_conflict ORDER BY section;
SELECT m.code AS shared_or_invalid, o.department AS proposed_manager,
       group_concat(sm.listing, ', ') AS participants, count(DISTINCT s.department) AS departments
FROM meeting m JOIN section o ON o.code = m.owner
LEFT JOIN section_meeting sm ON sm.meeting = m.code
LEFT JOIN section s ON s.code = sm.listing
GROUP BY m.code, o.department
HAVING count(DISTINCT s.department) <> 1 OR count(*) FILTER (WHERE s.department = o.department) = 0
ORDER BY m.code;
SELECT listing, meeting, count(*) AS duplicate_edges
FROM section_meeting GROUP BY listing, meeting HAVING count(*) > 1;
SELECT name, grantee, issuer, parent, action, scope, resource, within_department,
       program_subject, requires_membership, delegable FROM scheduling_grant ORDER BY name;
SELECT name, actor, action, scope, resource, within_department, program_subject
FROM scheduling_restriction ORDER BY name;
COMMIT;
