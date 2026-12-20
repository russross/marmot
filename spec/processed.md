Processed data graph
====================

Exact joins resolve to one common domain. Containment keeps a prepared row per member and marks the short row with `contained_by`. Retain only patterns with a compatible partner and intersect rooms. Keep separate student intervals. A shared instructor contributes to preference calculations on the long row. A short-only instructor keeps the short row. See [meeting joins](meetings.md#meeting-joins-target).

Prepare one consistent set of canonical input records after seed, edit, or restart. Derived values use natural keys. Clients receive raw facts and prepared results together. Only after resolving those keys may a solver assign dense indices local to this input.

Activities and domains
----------------------

1.  Retain every registration listing. Resolve [meeting references](input.md#multiple-meetings-per-section) before expanding domains. Emit one PreparedMeeting per physical owner, even with zero choices. Set its faculty to the attendees and list all participating registration codes. Require each pair of meetings participating in within-section attendance to avoid overlap, even without instructors.
2.  Expand room and slot tags to concrete members, union with explicit choices, sort and deduplicate. Reject unknown references used in expansion. Preserve raw selectors for editing. For each candidate slot, require continuous coverage on every meeting day for each attendee subject to windows. Adjacent availability windows can jointly cover a meeting. Explicit slots (including a concrete slot's namesake tag) bypass ordinary windows. An exact blocked slot always excludes that time.
3.  Meetings overlap if their term blocks intersect, day masks intersect, and each start precedes the other end. Full-term meetings intersect either block. Opposite blocks never intersect. Faculty availability uses the same weekly windows and blocked slots in both halves. Add a hard conflict for each common attendee reserving both times unless that person has an exception for that pair. Another attendee or an independent hard rule still prohibits overlap. Only reservations contend for rooms. Apply the symmetric pair exemptions in [meeting semantics](meetings.md).
4.  Preserve empty domains as diagnostics. Raw assignments remain available for optimistic repairs. Project valid assignments into the schedule, in deterministic meeting-key order. An assignment to an ineligible slot, activity or room, or one later in order colliding with an accepted assignment, produces a diagnostic. An explicitly changed invalid assignment rejects the commit. A missing activity's assignment is exposed as obsolete. For a violated hard anti-conflict, reject edits to participating assignments. When the violation arises from inputs, project the source activity as unplaced. Repeat until no hard anti-conflict is violated, since removing a source can remove another rule's matching target.
5.  Compute score and unplaced roster only when a placement exists. A solver certificate binds a fully placed assignment, objective, and matching leading score counts. Invalidate an obsolete prefix atomically. Missing reciprocal or deferred preference preparation precludes objective certification.

Curriculum projection
---------------------

Within each program, recursively expand included group memberships once per visited group. Apply the outer group's priority or reduction. Select original course listings and explicit sections. Two alternate listings of one course gain no pressure from course-only membership. For each listing pair in one program retain the minimum boost and maximum reduction. A reduction alone creates no pair. Keep a zero boost hard, otherwise use the larger numeric value of boost and reduction.

Traverse prerequisite and corequisite edges transitively from each course. Exclude reached pairs except direct corequisites in that traversal. For a soft pair between distinct courses add five times the sum of extra student choices, capped at two extras. Count each course's distinct registrations including unscheduled choices, exclude additional meetings, and honor its count override. Drop priorities at or above ten. Keep the strongest surviving priority per distinct offering pair across programs. Expand each side to the meetings participating in curriculum for that offering. Skip empty sides. Apply hard rules to every pair and skip identical meeting pairs within a shared activity. Keep soft rules grouped by offering pair.

For an anti-conflict, require a numbered source when ambiguous. Filter source and target memberships by matching participation, expand target courses and sections against original listings, map to activities, remove the source and duplicates, and keep each named rule independent even when source and priority coincide. Omit empty groups. A hard rule requires exact slot equality when the source and at least one target are placed.

Preferences and RPC results
---------------------------

Construct each attendee's preference roster from distinct physical activities minus every endpoint excluded for that person. Use this roster for all preferences, including room penalties, patterns, reciprocal requests and balancing. Inactivate requests with no roster or insufficient targets. Expand section avoidance against this roster and resolve numbered targets individually. Preserve request order in input. Prepare concrete room or slot targets from named groups. For section-specific room avoidance, annotate eligible rooms with the strongest applicable stated penalty for use when deriving common preferred rooms. Apply the last scalar setting for conflicting scalar requests. A faculty-wide avoided slot expands into individual rules for applicable sections. Activate matching shared day-off requests only when reciprocal and using the same representative days. Keep incomplete requests and explain missing counterparts. Balance active tiers as specified in [Scoring](scoring.md). Retain an infeasible local timetable for correction and emit a balancing diagnostic.

Keep inactive requests at their original authored positions with no effective priority. Reevaluate them against the current roster and domains before balancing. Never remove a request merely because higher-ranked preferences have already excluded its violating cases. An unavoidable penalty still counts.

*   Even spread requires at least three nonoverlapping classes on a checked day in one half of the term. At least two of those classes must be absent on another potentially occupied checked day. A three-to-one split matters. A two-to-one split is always acceptable.
*   Check room switches for a possible adjacent pair with a common unpenalized room and a choice of different rooms. Omit room packing when the minimum cover already reaches the upper bound on distinct rooms.
*   Check gap bounds against possible pairs on a checked day in overlapping term blocks. A minimum cluster length needs two short clusters because the first is waived. A single long meeting can violate a maximum. Retain possible longer chains when another meeting might bridge the gap.
*   A matching-pattern request needs two sections in overlapping blocks with distinct possible combinations of days per week and duration. Day-off requests can apply even to a single section.

These checks use local eligibility. They do not attempt to decide feasibility of the entire timetable. A solve can further simplify its own encoding after fixing excluded activities without changing the published ranks.

| Wire result | Meaning |
|-------------|---------|
| PreparedMeeting | Physical activity with owner, department, concrete rooms and slots, room requirement and reservations, room shares, attending and preference faculty, listings, credit hours and room_penalties (room, priority). |
| FacultyPreferenceList | Resolved requests with optional effective_priority and meeting keys for scoped avoidance. Preserve authored ranks in the raw list. |
| SectionConflict | first, second, priority. A canonical physical pair has empty meeting lists. A grouped offering pair supplies first_meetings and second_meetings. |
| AntiConflict | section, priority, empty courses, resolved sections. |
| Diagnostic | section, code, detail, optional faculty. Covers empty time/required-room domains, invalid or conflicting placements, hard anti-conflicts, and incomplete preferences. |
| PreferenceReport | text describing faculty priority redistribution. |
| PlacementScore | levels (50 signed counts), unplaced (activity keys). |
| SolveMetadata | comment, optimum_score_prefix, objective_hash, assignment_hash. Submitted alongside a placement change and published after validation. |

The solver derives the overlap matrix, inverse faculty rosters, hard-conflict lists, scoring criteria and reverse domain index from these records. Their semantics apply to all evaluators. The wire carries one natural-key representation. See [wire definitions](../proto/sync.proto) and [canonical paths](entropy.md).

Placement certificates
----------------------

Compute the objective digest as the Merkle root over the term leaf, room and slot leaves, and all prepared leaves except placement_score, solve_metadata and preference_report. Suppress certification when diagnostics report deferred balancing or a missing shared-day-off counterpart. For the assignment digest, sort complete assigned records by section code and hash the ASCII prefix `marmot solver assignments v1` followed by each serialized Assignment framed with its eight-byte big-endian length. The assignment digest uses the Assignment payload itself. A prefix survives only for a complete projection with matching digests and actual leading counts. Clear both digests when the prefix is empty.
