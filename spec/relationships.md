Scheduling relationships
========================

The repository design in `spec/authority.md` revises ownership and membership edges. The current contract below remains in force until migration.

Use the natural identities in [input](input.md) and [meetings](meetings.md). For a term snapshot build typed adjacency indexes keyed by reference. Inverses reflect the same facts. Query traversal never confers edit authority. Each relation yields distinct targets. Retain the originating curriculum groups for explanation. Assignment keys and numbered membership keys remain distinct even where strings coincide.

| Forward traversal                     | Reverse traversal                    | Definition or source                                                          |
|---------------------------------------|--------------------------------------|-------------------------------------------------------------------------------|
| section.offering                      | course.sections                      | Original registration course                                                  |
| section.owner                         | department.sections                  | Department of the course, independent of instructor affiliation           |
| faculty.home                          | department.faculty                   | Authored affiliation                                                          |
| section.instructors                   | faculty.teaches                      | Assigned roster, including unscheduled sections                               |
| section.memberships                   | section_meeting.listing              | Local numbered participation records                                          |
| section_meeting.explicitRooms         |                                      | Individual member room requirements                                           |
| section_meeting.explicitSlots         |                                      | Individual member time requirements                                           |
| section_meeting.roomTags              |                                      | Individual member room groups                                                 |
| section_meeting.slotTags              |                                      | Individual member time groups                                                 |
| section_meeting.physical              | meeting.memberships                  | Direct reference to the physical owner                                        |
| meeting.owner                         | section.ownedMeetings                | Unique owning listing                                                         |
| meeting.prepared                      | prepared_meeting.source              | Same physical key, effective facts from preparation                           |
| meeting.join                           | prepared_join.schedule              | Stable join with the physical scheduling record                               |
| section_meeting.join                   | prepared_join.components            | Stable join containing this authored component                                 |
| prepared_join.manager                 |                                      | Department responsible for shared scheduling                                  |
| prepared_meeting.attendees            | faculty.attends                      | Union after contributions and additions                                       |
| prepared_meeting.eligibleRooms        | room.eligibleMeetings                | Prepared room choices, independent of occupancy and actor                     |
| room.allocatedTo                      | department.allocatedRooms            | Explicit allocation, empty authored list expands to all departments           |
| program.sections                      | section.programs                     | Original listings selected by curriculum rules as defined below               |
| program.courses                       | course.programs                      | Named courses plus courses of explicitly selected sections                    |
| section_conflict.meetings             | meeting.conflicts                    | All distinct physical participants in a direct or grouped conflict            |
| conflict_group.includes               | conflict_group.includedBy            | Direct same-program links, with a separate named transitive expansion         |

A course selector covers every original listing of that course, including unscheduled listings. An explicit listing contributes its course to discovery without adding sibling listings. Program discovery takes the union of all its student and conflict groups including disabled groups and reductions. Includes stay inside one program, so the union already contains their members. Report direct contributing group refs as evidence. Apply the [scoring projection](processed.md) separately, including enabled state, recursive includes and discounts. Never substitute scoring pairs for authored interest.

A program and a course each have an owner department. Faculty preferences and availability belong to the faculty key. Groups link to their program. A room links to its building. Prepared eligible slots are independent of occupancy. An assignment links to its physical meeting when present, slot and optional room. Raw assignment presence does not prove placement validity. Refer to the live catalog for exact traversal names.


Effective facts
---------------

Raw assignment rows are the optimistic repair records. An effective assignment exists only for a prepared meeting with a stored assignment and a projected placement whose unplaced list excludes that meeting. A roomless placement has a null room. There is no effective assignment without a placement.

Meeting choices expose explicit options, authored tags and prepared domains separately. Availability exposes blocked slots. Prepared attendance and preference participation use separate edges. Violations and prepared pair conflicts traverse to physical meetings. Group descendants follow same-program includes once per distinct reached group and exclude the origin. A group supporting program membership appears once as evidence even when several selectors match.

When both meeting arrays are empty, link the physical endpoints in `first` and `second`. For grouped conflicts, link the union of `first_meetings` and `second_meetings` and retain one conflict record. The offering identifiers in a grouped conflict do not identify meetings. Link participants regardless of priority or current placement.

Read access is universal. A read identifies the typed record or the source, edge name and target of a traversal. For aggregates and projections, read access covers all contributing facts. A writable relationship maps separately to its managing resource and action.


Named anti-conflicts
--------------------

Follow `program.antiConflicts` and its inverse `anti_conflict.program` for ownership. Source and target references express scheduling constraints.
