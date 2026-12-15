Meeting semantics
=================

This specification governs the effects of exceptions on [preparation](processed.md), [scoring](scoring.md) and [authorization](authorization.md). See the [rule audit and examples](../doc/meeting-mechanisms.md) for rationale and acceptance checks.

A meeting is one independently placed weekly pattern. Resolve effects from the complete input graph before solving. Keep named policies in authoring and authorization. Publish the resulting domains, reservations, relationships and scoring inputs to all evaluators.


Records
-------

| Record               | Identity                              | Owns                                                                                       |
|----------------------|---------------------------------------|--------------------------------------------------------------------------------------------|
| Section              | Section code                          | Course, department, registration, teaching assignments, workload, block and alias          |
| SectionMeeting       | Section code and local number         | Meeting reference, faculty contribution, student participation and contact contribution    |
| Meeting              | Owner code and local number           | Time and space choices, component bell details, physical attendance overrides              |
| FacultyException     | Faculty and unordered meeting pair    | Specific overlap permission and reason                                                     |
| RoomException        | Room and unordered meeting pair       | Specific room sharing permission and reason                                                |
| Assignment           | Meeting key                           | Selected slot and optional room                                                            |
| PreparedMeeting      | Meeting key                           | Concrete domain, block, listings, effective attendees, reservations and preference facts   |

*   Create the ordinary meeting and its membership with the section in one operation. Supply defaults in the authoring API. Give meeting 1 exactly the same structure as meeting 2. An unscheduled section has no meetings and can still carry workload. Missing choices on an existing meeting are a scheduling problem.
*   Keep stable local numbers for selectors and exports. Keep the key distinct in type from a listing selector. A direct link to a meeting removes reference chains. Require at least one primary membership, compatible blocks and no repeated meeting within a section. Whole-section aliases follow the primary and add no independent claims.
*   Store each physical fact once. Derive participants through memberships, retaining the origin of each contribution for explanations and authority. Deduplicate people and meetings before counting. A negative contribution from one section cannot erase a positive contribution from another.
*   Use typed alternatives where states exclude each other. For example, roomless, reserve a selected room and report a selected room without reserving it have three distinct meanings. Avoid a generic list of scoring rules to ignore.


Meeting keys and renames
------------------------

Each physical meeting has exactly one owning membership. Its natural key is the owning section code, a dot and that membership's local number, including `.1` for the first meeting. Use decimal numbers from 1 through 4294967295 without leading zeroes. Preserve gaps and never renumber surviving memberships on deletion or reordering. A bare section code selects the offering.

Keep a membership selector and a physical meeting key distinct even when their text coincides. If `CS 1400-02.2` refers to `CS 1400-01.1`, use the former to edit the second section's participation and the latter to assign the shared meeting. Renaming section 02 changes only its own selectors and any meetings it owns. Renaming section 01 changes the shared meeting key and the reference from 02, preserving 02's local number.

Apply the [transaction rename cascade](transactions.md) to direct and course-induced section renames. Rewrite owned meeting keys and all affected references atomically, including memberships, assignments, exception endpoints, preference and curriculum selectors, policy bindings and grants. Preserve the distinction between listing, membership and meeting references. Reject collisions or incompatible shared blocks in the resulting graph. Apply the same mapping to the score baseline and candidate, then regenerate prepared facts and validate placements. Require explicit transfer or removal before deleting a shared owner. A college administrator transfers ownership by renaming the physical meeting to an existing membership. Rewrite physical references, including the assignment and meeting grants. Preserve local membership selectors and their placement grants.


Faculty commitments
-------------------

Each membership contributes the section's assigned faculty by default. Allow no contribution or an explicit roster. Union contributions and any meeting-only attendees. Require explicit attendance review for shared meetings with different teaching rosters. Keep teaching responsibility and placement authority independent of attendance.

Default all three effects on for each distinct attendee. Support independent overrides per meeting and person, subject to the preference invariant below.

*   **Availability** filters time choices using the ordinary window, explicit slot and blocked slot rules. Disabling the window check does not itself authorize a blocked slot.
*   **Occupancy** excludes simultaneous teaching against other bookings for that person. A faculty pair exception waives only that person's conflict for that pair. Preserve other instructors, unrelated bookings and all independent rules.
*   **Preference participation** includes the meeting in that person's preference roster. Apply it consistently to avoidance, patterns, day counts, room cover, switches, clusters, gaps, reciprocal requests and balancing. Recompute active requests and ranks from the resulting roster and original domains.

Meetings counted for one person's preferences must be mutually nonoverlapping. Validate this before solving. Require exclusion of at least one endpoint of a permitted faculty overlap from that person's preference roster. Keep exclusions stable when placements move apart. Removing a reservation must preserve the same invariant. Never infer an extra hard exclusion merely to make a preference roster valid.

Retain one workload total per primary section, divided equally among assigned instructors. Preserve unknown versus zero. Meeting count, attendance, overlap, preference participation and placement have no effect on workload. Defer explicit workload allocations.


Student commitments
-------------------

Each membership independently controls three effects, all enabled by default.

*   **Within-section attendance** makes every pair of participating meetings of the offering hard conflict. Excluding a meeting removes only that membership's contribution to those pairs.
*   **Curriculum conflicts** include the meeting when expanding an offering into hard conflicts and grouped soft penalties. Preserve the existing choice discounts, hard self-conflict check and one soft penalty per offering pair.
*   **Anti-conflicts** allow the membership to serve as a source or target of exact-slot matching. An excluded source creates no obligation. An excluded target neither activates nor satisfies a match. Explain inactive explicit selections. Preserve the single-source requirement and existing placed-target rule.

Filter memberships before resolving and deduplicating physical keys. A numbered selector uses the named membership. Course and listing selectors retain a meeting if any selected membership qualifies. Remove the source from its own target set. Omit empty groups. A preset can disable all three effects together.

Count contact minutes independently per membership, enabled by default. Keep component bell checks independent of the section total. A meeting adds no registration choice. Preserve separate listing exports and capacity review for students sharing a room.


Space and partial schedules
---------------------------

Distinguish a roomless meeting, a selected room with an exclusive reservation by default, and a reported location without a reservation. The last still requires an eligible, authorized room. It neither blocks other occupants nor induces displacement by them. Room preference participation is independent of exclusivity. A missing required room leaves the meeting unplaceable.

For a confirmed shorter class inside a longer booking, use pair-specific sharing. Retain both reservations, fix the reviewed room and times, and validate common starts and containment on the shorter meeting's days and term block. Waive only the specified room and common instructor conflicts for that pair. Count the longer booking for the common instructor's preferences. Preserve separate student time, minutes and workload. Review combined seat demand. This policy confers no exception on any unconfirmed seed pair.

Either booking alone must still protect its resources from third parties. Room sharing is symmetric and nontransitive. Track both occupants in search and undo. For room groups with pair exceptions use direct SAT exclusions for every nonexempt collision, including identical slots, since shared occupancy proxies lose the identity of the users. Preserve ordinary constraints between the pair for all other reasons.


Authorization and execution
---------------------------

*   Keep teaching assignments and management rights independent of attendance, preference and credit effects. Require ordinary authority over affected listings, resources and placements, including shared participants. Reserve arbitrary edits to exceptional effects for administrators. Record the reason and affected parties.
*   Delegate a named operation with typed parameters and scope. On the server, check the grant and validate the complete before and after graph against the approved transformation. A preset label sent by the client grants nothing. Show the exact effects in review. Revalidate dependencies on later edits, including tag changes, roster changes, unlinks, renames and deletion. Require fresh authority to broaden or detach an exception.
*   Prepare effective facts before publication. Include membership and exception dependencies in reviewed edits, canonical records, replication and objective invalidation. Rebuild placement projection and diagnostics. Preserve authorization checks, protected scores, closures, pins and room permissions even when occupancy is waived.
*   Use the same prepared facts for manual review, search, DFS, SAT, maximum coverage, blocker explanations and commit. A filtered hard edge or roster can use existing machinery. A new reservation mode changes occupancy indexing, collision checks in both directions, undo and both SAT encodings. A new relation needs its complete dependency set in every affected checker.
*   Keep mandatory placement, overlap arithmetic, score weights, choice discounts, certification and authorization outside meeting overrides. Those define the common problem. A legitimate new goal such as maximizing complete registrations needs a separate objective decision.


Deferred decisions
------------------

The current exact blocked-slot exclusion remains in force pending a separate decision on whether it can ever be waived. Dependent reservations, flexible containment, explicit workload allocations and separate travel accounting are outside the initial design.
