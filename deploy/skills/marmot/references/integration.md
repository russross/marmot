CSET screen checklist
=====================

Follow [the first integration sequence](../../index.md). Retain the familiar gestures when their effects are precise. A saved edit changes one shared term. Use session state for published data and the draft for pending values. Local view state can hold filters, sort order, expanded panels, step progress, zoom and selections.

| Screen or gesture                 | Implementation and acceptance check |
|-----------------------------------|-------------------------------------|
| Semester picker                   | Read `calendar()`. Display the one active term. Disable cross-term copy and switching. |
| Dashboard statistics              | Use `summary()` for term counts. Derive filtered display counts from the corresponding typed rows. Label listings, meetings and assignments separately. |
| Courses and faculty tables        | Replace mock IDs with `watchInputs` references. Preserve names, suffixes, inherited values, unknowns and full rosters. A department transfer is a reviewed edit. |
| Rooms and bell blocks             | Read rooms, buildings, slots and tags. Show eligible resources and current reservations separately. Preserve reported locations. Show peer department grants and distinguish open rooms from overrides. Leave map uploads and utilization targets disconnected. |
| Department Objectives, faculty    | Use workload rows and release items. Edit the faculty record or section roster as appropriate. Verify a release contributes to total workload with unchanged limits. |
| Department Objectives, courses    | Separate requested counts, planning pools and participation flags from explicit listings and assignments. Offer creation as a confirmed batch. Test that a planning-only edit leaves the timetable intact. |
| Department Objectives, groups     | Show student groups alongside conflict groups. Edit ordered requirements and alternative sets separately from includes and reductions. Require student priority 1–9. |
| Submit and reopen                 | Show actual closure status and history. Let each role perform only its authorized transition. A progress checkmark is local until the server records a submission. |
| Preferences library               | Replace three weights and arbitrary rules with templates that produce supported ordered requests. Keep unsupported intent visible as an open design question. |
| Timetable and room grid           | Use `watchTimetable`. Render one shared block per weekday and distinguish term halves. Link unplaced and invalidated assignments. |
| Instructor picker                 | Allow team selection, or show every instructor and lock roster edits on team-taught records. Represent an undecided teacher by an empty roster. |
| Drag, drop and swaps              | Use `destinations`, `reviewMove` and `reviewPlacement`. Confirm displacements and score changes. Never drag an old stored assignment as if active. |
| Conflict badges and dismissals    | Separate `lints` from `score().violations` and rejected moves. Local dismissal changes no scheduling fact. |
| Generate                          | Stream the worker directory and solve status. Review candidates and persistent omission warnings before committing. |
| Undo and redo                     | Keep form history within an open draft. After publication a reversal is a new reviewed edit. |
| CSV and reports                   | Validate external rows against real keys and present proposed changes before any import. Never replace synchronized data with demo CSV rows. No central scheduling submission action is available. |

Uncommon details
----------------

A read-only summary with REPL editing is acceptable for owner transfer, attendance overrides, contained bookings, overlap exceptions, complex team rosters and policy administration. Preserve unsupported values on unrelated saves. Keep the normal path for a single registration with one meeting simple.

Send precise examples to the maintainer for unsupported constraints. For “same day”, ask whether MWF and MW count and whether different time patterns are allowed. For simultaneous courses, identify the source section, qualifying target sections and required match count. For cross-listing, identify the participating registrations and whether they share all or only some meetings. A course pair alone is insufficient.

Rehearsal
---------

Check the read-only application against a shared lecture with separate components, an unscheduled offering with workload, a roomless synchronous meeting, an unplaced activity and a multi-instructor roster. Use `begin()` before experimenting with local edits and `rollback()` at the end. Test both scope changes and lost-scope handling. Ask the operator to coordinate committed tests for simultaneous editors, denied writes, stale reviews, solve candidates and account recovery on disposable data.
