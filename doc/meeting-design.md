Multiple meetings per section
=============================

The [input specification](../spec/input.md#multiple-meetings-per-section) records the accepted behavior. The implementation notes below cover [preparation](../spec/processed.md) and [scoring](../spec/scoring.md).


Identity and storage
--------------------

Keep one listing per registration choice and one prepared activity per physical room and time pattern. A listing can require several activities. Several listings can require the same activity. Store each placement once.

*   Keep `Section` and its first meeting as today. The listing owns registration, course, department, roster, workload, credits, contact hours, campus, block and capacities. Preserve unscheduled offerings and whole-section cross-list aliases.
*   Use a numbered meeting key where a rule needs a particular meeting. Keep the bare code as the first assignment key. Show `CS 2810-01.1` in a multi-meeting editor and accept it as an explicit first-meeting selector. In a listing selector `CS 2810-01` always means the entire offering. A single-meeting editor needs no number.
*   Keep the first meeting inline by default. Add sparse meeting records for further meetings and overrides. Store a stable number unique within the section. Allow gaps. Reserve the final dot and positive integer for meeting references. Moving a meeting, changing row order or deleting a sibling must preserve references.
*   A section's numbered meeting either owns its physical details or points directly to an owned meeting via `shared_from`. Allow either role at any number, including 1. Only the owner supplies rooms, slots, tags, room requirement and attending faculty. Reject reference chains, duplicate participation, incompatible blocks and conflicting local details. A whole-section cross-list alias still inherits the full set through `primary_section`.
*   For BTEC 2050, put 09:00 and 10:00 on the respective first meetings. Give 11:00 one owner and link the other section's second meeting to it. For the provisional BIOL pairs, link the first meeting and keep the second meetings separate. Each listing retains its own export rows. Check authority across participating sections and require explicit transfer or removal before deleting the owner.

Resolve membership once before filtering availability. Index the distinct activities per offering. Publish the participating listing keys and effective roster per activity. Derive A/B and Hurricane rules from the base code. For example, `01B.2` belongs to the second half. The solver only needs dense activity indices and the lists used by grouped criteria.

The [seed examples](../data/fall2027-review.md#meeting-patterns-and-seed-conflicts) supply two checks on this model. CHEM 3100 has one course choice and two activities. Its instructor has two Tuesday classes. BTEC 2050 provisionally has two course choices, three activities and four exported rows. A pair of independent copies of the common meeting could drift apart during a solve and would collide in SET 303 if placed together.

Independent domains permit any combination across components. Keep exact assignments where preserving a common room, a particular order, distinct days or a break between meetings matters until the department confirms which combinations are valid. Multiple required meetings also leave the borrowed-room problem open. A borrowed slot and regular options are alternatives for one activity.


Meeting attributes and presets
------------------------------

The section roster determines workload and teaching responsibility. A physical meeting's attendance determines faculty availability and automatic conflicts. Each listing independently specifies whether the meeting contributes to contact minutes and curriculum conflicts.

*   `attending_faculty: Inherit | Explicit([FacultyKey])` defaults to the section roster. An explicit empty list means no tracked faculty must attend. An explicit list can name a subset of a team or a different instructor. For a shared meeting, allow inheritance when the rosters agree and require an explicit roster otherwise. Count each attendee once.
*   `counts_toward_contact: bool` defaults to true on the section's meeting reference. This lets a shared activity contribute to each applicable section once. A separate expected duration can still be checked against the meeting's own bell rule.
*   `participates_in_curriculum: bool` defaults to true on the same reference. Apply it when expanding both course and explicit section selectors for curriculum conflicts. A false value leaves placement, room occupancy, sibling conflicts and faculty rules intact.
*   Workload is already a section total. No meeting contributes additional workload. Preserve the current cross-list and team-teaching accounting. Two independently credited sections sharing one meeting retain their own totals. Review the authored totals if those sections represent a single teaching assignment.

Apply a preset once in the importer or editor and store the resulting editable attributes. A known leader can be assigned explicitly. No solver rule needs to identify SI.

| Preset   | Attending faculty | Contact minutes | Curriculum conflicts | Bell rule       |
|----------|-------------------|-----------------|----------------------|-----------------|
| Ordinary | Inherit           | Include         | Include              | Section default |
| SI       | Explicit empty    | Exclude         | Include              | One-hour SI     |

Students qualify for a distinct SI section and are expected to attend its supplementary meeting. Selecting that section includes the lecture and the supplementary meeting. An overlap with either or both incurs one soft penalty against the same other offering. If the lecture is shared, a clash with one group's SI meeting affects only that group.


Scoring decisions
-----------------

| Rule                                      | Behavior                                                                                                                  |
|-------------------------------------------|---------------------------------------------------------------------------------------------------------------------------|
| Credits, workload, seat and waitlist caps | Once per offering under current alias and team-teaching rules. Check shared room demand across participating enrollments. |
| Weekly minutes                            | Sum duration × days for participating meetings marked for contact credit. Check individual meeting rules separately.      |
| Eligibility, availability, room occupancy | Per physical meeting. Preserve explicit-slot behavior, exact blocks and roomless synchronous meetings.                    |
| Unplaced at P0                            | Once per missing physical meeting. Show incomplete offerings separately and flag them before export.                      |
| Within an offering                        | Hard conflict every pair of distinct meetings even with no instructor.                                                    |
| Shared faculty                            | Hard conflict a pair if any common attendee lacks an exception for it.                                                    |
| Course choices and discounts              | Count distinct primary offerings as today, including unscheduled choices. Extra meetings and SI add zero choices.         |
| Hard curriculum                           | Forbid every overlapping pair across the two required sets. Report a shared required activity as an incompatible choice.  |
| Soft curriculum                           | One violation per resolved offering pair if any placed components overlap. Show the contributing meeting pairs.           |
| Anti-conflict                             | One source meeting and a set of target meetings. Match an exact slot as today. Require an explicit multi-meeting source.  |
| Avoid a room or slot                      | Expand a listing-wide request to eligible meetings on the owner's preference roster. Allow a numbered target.             |
| Match time patterns                       | Compare explicitly selected meetings. A lecture need not match its own lab.                                               |
| Day off, reciprocal day off               | Use occupied days on each instructor's preference roster. Preserve existing rule counts.                                  |
| Even spread                               | Count distinct meetings on the preference roster per checked day, including two meetings of one offering.                 |
| Minimize rooms                            | Count distinct rooms on the preference roster. Derive minimum room cover from its domains.                                |
| Room switches                             | Apply the common-room test to adjacent meetings on the preference roster.                                                 |
| Short and long gaps and clusters          | Use preference roster intervals. Preserve the short-cluster waiver, priority grouping and mixed-block rules.              |

Apply program reductions, prerequisites and choice discounts to the original listing pairs. Resolve whole-section aliases and retain the strongest surviving priority per offering pair before expanding to activities. Two overlapping components of CHEM 3100 against the same offering cost one penalty. A clash with the shared BTEC 2050 meeting can affect both registration choices. The existing choice discount still assumes another section helps even when both share the offending time. The [curriculum proposal](curriculum-design.md) could instead test complete paths using each choice's entire meeting set.

P0 by meeting preserves incremental moves and current SAT pins. Two half-placed offerings can tie one complete and one wholly unplaced offering. If maximizing usable registrations matters more, specify coverage by complete offering as a separate decision. Avoid making one missing component free to leave the others unplaced without considering that trade-off.

For anti-conflict course targets, expand to distinct eligible meetings and remove the source. Allow a numbered target to narrow the set. Flag ambiguous existing source or pattern references when adding a meeting. Requiring every component to match would change the meaning of those requests.


Faculty overlap exceptions
--------------------------

Store `{faculty, other, reason}` in the excluded owner's `overlaps` list. Key by faculty and a canonical pair of distinct physical meetings. The ignored meeting must be one of the two. Resolve shared references first. Require authority over both endpoints and validate that the named instructor attends both. If another faculty member attends both, their conflict remains until separately waived.

Skip only that instructor's contribution to the automatic edge before merging hard and soft rules. Preserve availability, sibling exclusions, rooms, curriculum and all unrelated pairs. An exception permits overlap at any eligible time. Narrow the individual domains to restrict it. An exception never forces simultaneous placement.

During preparation subtract the union of ignored meetings from each attendee's preference roster. Exclusion lasts while any record names the meeting, even if the pair moves apart. Another exception can exclude the other endpoint too. This guarantees that any two meetings still counted for the instructor cannot overlap. No placement-dependent rule, interval merging or loss of unrelated preferences is needed. Show the effective exclusions in inspection.

The seed allows Eric Pedersen to overlap SE 4990-01 with UXD 6650-01. Keep him on both attendance lists and ignore SE 4990-01 for his preferences. An empty attendance list would also free him for unrelated assignments. Both bookings still reserve rooms and carry workload.


Implementation references
-------------------------

*   [Authored records](../spec/input.md#multiple-meetings-per-section) and [editing](../spec/api.md#multiple-meetings) define keys and fields.
*   [Preparation](../spec/processed.md) resolves physical ownership, attendance and offering conflicts. [Scoring](../spec/scoring.md) defines the incremental and SAT objectives.
*   [Seed preparation](../data/README.md#preparation) describes the overrides and comparison workbook. The [term review](../data/fall2027-review.md#meeting-patterns-and-seed-conflicts) records unresolved attendance, sharing and minute decisions.
