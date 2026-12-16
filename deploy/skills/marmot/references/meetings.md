Meeting and registration identity
=================================

One registration can have zero or several meetings. One physical meeting can serve several registrations. A placement attaches to one physical key. A timetable renderer should build a map keyed by `row.meeting.code`, then link each `section.memberships` entry by its `meeting` value. Use the local `code` to edit participation. A primary's membership can serve aliases.

| Case                        | Representation |
|-----------------------------|----------------|
| Ordinary class              | One listing, one membership and one physical meeting, usually `.1` |
| Arranged or asynchronous    | `unscheduled:true`, no meetings, possible roster and workload |
| Synchronous online          | Scheduled meeting with an eligible slot and no physical room |
| Whole-section cross-list    | Alias registration points to `primary_section` and follows the primary's meetings |
| Shared component            | Different local memberships name the same physical meeting, other meetings stay independent |
| Lecture with additional SI  | Independent numbered meeting, normally no instructor contribution or registration contact credit |
| Unplaced class              | Scheduled meeting with no effective placement |

For example, `BTEC 2050-01.2` can be attended by both BTEC registrations while each retains its own earlier meeting. Draw a single shared block with links to both. Each listing keeps its own seats and teaching assignment. A second example is a pair of BIOL registrations sharing lecture while retaining separate SI meetings. Use the live graph to discover these relationships.

Registration suffix A or B on a numeric identifier denotes the first or second half of the term. Other identifiers are full term. Use `block` from the timetable. Opposite halves can occupy the same weekly pattern. Keep suffixes in keys. Use stable positive local numbers, with no leading zeros. Do not renumber after deletion. A registration has no final dot-number.

Editing
-------

*   `addSection(code, fields, first)` returns a group of writes. Use `editInputs` to stage it. For aliases and unscheduled listings the constructor emits only the registration. Preserve independently editable capacities and curricular identities.
*   `addMeeting(localCode, fields, participation)` creates another owner. `supplementalInstruction` supplies SI defaults. `shareMeeting(localCode, physicalCode, reason, faculty)` creates one membership. To change an existing one, edit it and remove unused owners together. Use a confirmed section-level relationship, even when a course picker is the starting point.
*   `attending_faculty:null` inherits the roster. `{names:[]}` contributes nobody. Participation is the union across memberships plus `additional_faculty`. For different teaching teams use explicit contributions. Display `domain.faculty` as attendees and `instructors` as the teaching roster.
*   Membership switches independently control contact counting, within-section conflicts, curriculum and matching. Null defaults to true. Changing attendance never distributes workload.
*   `concurrentTeaching` and `containedMeeting` are narrow exceptions with reasons. They replace lists in their generated patches. Preserve existing exceptions. An allowed overlap with one participant never cancels other conflicts. Use [the API rules](../../api.md#multiple-meetings) for ownership transfer, contained bookings and named grants.

A minimal editor can show shared or exceptional configurations read-only. Link the affected codes and explain that the REPL handles the edit. Keep all related records intact when editing a simple field.
