Authority and submission
========================

Authentication identifies an account. Faculty accounts use the faculty identity. Dedicated administrator logins are separate accounts and need `actingRole:"college-admin"` in credentials to exercise the college role. Never infer authority from a short name, a department selector, being listed as instructor, or membership in the administrator list alone.

`session.policy()` returns the published policy or null when unavailable. Inspect current grants, restrictions, closures, administrator membership and score protection. Recheck after every update. View scope can be broader or narrower than write authority. For a single control, call `session.allowsAction(action, resourceKey)`. Example pairs:

| Resource key                          | Relevant actions |
|---------------------------------------|------------------|
| `account/<account>`                   | ChangeOwnPassword, AdministerPassword |
| `faculty/<name>`                      | FacultyProfile, FacultyIdentity, FacultyAffiliation, FacultyWorkload |
| `availability/<name>`                 | FacultyAvailability, FacultyHardExclusions |
| `preferences/<name>`                  | FacultyPreferences |
| `course/<code>`                       | CourseCatalog, CourseOwnership, CourseOfferingPlan |
| `section/<code>`                      | SectionRegistration, SectionRoster, SectionDelivery, SectionListings |
| `meeting/<physical key>`              | SectionRoomOptions, SectionTimeOptions, SectionRoster, SectionDelivery, SectionListings |
| `assignment/<numbered selector>`      | Placement, PersonalPlacement |
| `room/<name>`                         | Room, AllocateRoom, SpecifyRoom, OverrideRoomAllocation, PlaceInRoom |
| `department/<name>`                   | SubmitDepartment, ReopenDepartment, ManageFacultyEditing |
| `conflict_group/<dept>\0<program>\0<name>` | CurriculumRule, with real NUL delimiters |
| `student_group/<dept>\0<program>\0<name>` | CurriculumRule, with real NUL delimiters |
| `anti_conflict/<source>`              | CurriculumRule |

Actions are case-sensitive. Use the exact supplied name, including spaces. An operation can require several checks. Changes to shared participants, placement, newly introduced rooms, cross-department transfers and tag membership can require authority on additional resources. For creation, removal, actual placement or a batch, rely on review of the complete proposed transaction. A matching prohibition overrides a permit. Grants can depend on a parent grant, department membership and the issuer's continuing authority.

Personal placement lets authorized instructors change their own preferences and move eligible activities they teach. The complete change must preserve other people's penalties, including joint ones, and cannot worsen the curriculum vector or unplaced count under the personal comparison. A protected prefix can also constrain general editors. Use the returned denial, personal or protected-score result.

Submission
----------

Save outstanding scheduling edits first. A department submission creates a closure. A college administrator can reopen it. Reopening leaves other restrictions, including term closure, in force. Treat each event's actor and department as names recorded at the time. Notes are visible to scheduling readers.

    const review = await session.reviewPolicy([
        { kind: "closure", department, closed: true, note }
    ]);
    // Display review.changes and review.result, then await explicit confirmation.
    await session.applyPolicy(review);

For reopening use `closed:false`. Always pass the selected department. Omitting it controls the entire term. Show `policy().closed_departments` and `term_closed` as current facts and `submissionHistory()` as chronological context. A repeated state creates no event. Review adds none. Retry an uncertain policy operation with the same review. A concurrent policy change requires a new review. Do not represent submission as a local lock or a rollback of a published edit.

Account and grant management can remain in the operator's REPL. `setPassword(account,password)` applies immediately. Only a college administrator can reset someone else's password or clear a verifier using null. Resetting another account revokes its sessions. Creating a collaborator through a policy change does not set its password.
