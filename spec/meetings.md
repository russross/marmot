Meeting semantics
=================

The repository design in `spec/authority.md` revises physical identity, memberships, scheduling authority and individual workload. The current contract below remains in force until migration.

This specification governs the effects of exceptions on [preparation](processed.md), [scoring](scoring.md) and [authorization](authorization.md). See the [rule audit and examples](../doc/meeting-mechanisms.md) for rationale and acceptance checks.

A meeting is one independently placed weekly pattern. Resolve effects from the complete input graph before solving. Keep named policies in authoring and authorization. Publish the resulting domains, reservations, relationships and scoring inputs to all evaluators.


Meeting identity and management
-------------------------------

The server assigns opaque decimal strings to `section_meeting.meeting_id` and, while shared, `meeting.join_id`. Keep them as strings. Omit them from patches and new records. Preserve returned IDs in whole-record replacements and preconditions. Read the committed snapshot for newly assigned IDs. Continue to address records by code. Display section names and footnotes instead of IDs. A rename preserves identity. Deleting and recreating a member or dissolving and recreating a join allocates a fresh identity. Allocate inside the SQLite write transaction.

Each `section_meeting` can narrow the common options through `rooms`, `room_tags`, `slots` and `slot_tags`. Combine alternatives within a member and intersect across members. Leave both lists for a dimension empty to accept all common options. Supply empty arrays for new fields in whole-record clients. Patches can omit unchanged fields.

Use `joinMeetings(codes, {manager, reason, crossListed})` to stage an exact join of existing ordinary components. Supply the activity selector first and retain that order for `dissolveMeetingJoin(codes)`. The manager needs `ManageMeetingJoin`. Each component keeps its own ID and requirements. Review placement changes and score protection in the same draft. Changing a roster or an attendance exception still needs separate authority.

For a contained pair, pass the longer component first and set `relation: "contains"` in `joinMeetings`. Both require rooms. The shorter membership has `contained: true` and its prepared row names the longer component in `contained_by`. Existing memberships default to false. A destination’s `paired` field gives the other selector and slot as a two-element array. Pass the complete destination to `reviewMove` to retain that choice. Without a paired slot the first compatible option is selected. Explicit placement batches must leave both placed together or both absent.

Set `meeting.manager` to a participating department in the same transaction that introduces a second department. With one department the manager defaults to that department. The current manager can hand off placement and room and time choices by changing this field to another participating department.


Compare slot patterns by days, start and duration. Use the common slot name for placement. Resolve named options and tags before intersecting. Unknown references are invalid even if another member excludes them. An empty intersection produces a diagnostic naming the registrations. The activity has no solver choices. A member filter never overrides a faculty restriction or grants a room privilege.


Meeting joins target
--------------------

Atomic exact and contained joins accept stable IDs in scheduling transactions. Storage 14 keeps join identity, management and cross-listing designation in separate rows. Storage 15 binds each joined component by stable meeting ID. Storage 17 stores the scheduling component by the same stable ID. Remaining local references use selectors. Fixed room exceptions below remain independent exceptions and do not imply a join. A Meeting belongs to exactly one Section and carries its own options, attendance, student participation and contact settings. Move the former SectionMeeting effects onto that meeting. A MeetingJoin binds distinct meetings. Each meeting belongs to at most one join. No chains or nested joins. Keep the designation and reason separate from the scheduling relation.

*   **Exact** joins two or more meetings. Require the same weekly pattern, term block and room. Each member keeps its own requirements. Prepare their intersection, taking equivalent patterns into account.
*   **Contains** binds one longer and one contained meeting. Require the same room and start time on every day of the contained meeting. Its days, active dates and minute intervals must fit inside the longer meeting. Generate compatible pairs from both domains. Do not require equal finishes, equal day sets or fixed historical choices. A historical overlap alone never authorizes a join.

One unjoined meeting or one entire join prepares as one atomic activity. A time choice identifies a complete tuple of member patterns. Exact joins can use one common pattern. Intersect room domains and apply every applicable instructor's availability over their actual attendance. Retain eligibility restrictions on combinations. No member may remain placed alone. Place, unplace, pin, displace, restore and commit the entire activity together, including partial schedules. A change that invalidates a placement must account for the entire eviction under the existing transaction rules.

Accept structurally valid joins with no feasible combination. Publish an empty domain, identify all affected sections as unplaced for this activity and explain which requirements conflict. Preserve independent meetings of those sections. Count the unplaced activity once at priority zero. Keep the same diagnostic and fixed absence in solver preparation. Reject malformed joins separately.

Suppress only the ordinary mutual conflicts between joined members. Never suppress other meetings of the same sections or their interactions with third parties. Use these projections consistently in preparation, incremental scoring, search, SAT, review and export.

*   **Rooms.** Reserve the union of occupied intervals. Report peak simultaneous seat demand for planning, counting each attending registration once during each interval. Capacity alone neither rejects a placement nor adds a penalty.
*   **Faculty.** Apply every attending instructor's requirements and preferences, including competing requests. For each instructor and day collapse overlapping attendance within the join into one occupied interval. Preserve independent adjacent classes. Use these intervals for availability, gaps, clusters, spread and room changes. An instructor attending only the short meeting has no obligation during the remainder.
*   **Students.** Retain each member's own intervals, contact minutes, matching and curriculum participation. Evaluate external conflicts on those intervals with the existing scoring deduplication rules. A third class after the shorter interval may conflict only with the longer group. Workload remains independent of the join.

SAT selects a complete compatible tuple and a common room, subject to joint eligibility. Derive exclusions against other activities from the relevant projected intervals. Search moves and restores the same tuple. Neither engine may satisfy a join merely by waiving a collision.


Cross-listings target
---------------------

Replace registration aliases with ordinary sections and exact joins between corresponding meetings. Retain cross-listing as an explicit designation of the participating registrations. Preserve separate course identities, prerequisites and registration rows. Report cross-listing as the reason for sharing in the completed schedule, identifying the affected listings. Neither exact joining nor differing course prefixes establish cross-listing by themselves. A shared component may coexist with independent components.

Cross-listing keeps independent rosters. A client instructor link or unlink applies the same change to each directly cross-listed registration by default. Preserve unrelated instructors, existing overrides and intentional differences. Allow explicit section-only edits. Authorize each changed roster independently and commit all or none. Ordinary shared components never imply synchronized roster edits.

Acceptance examples include BTEC 2050-01 and -02 with two independent activities and one exact join, and a hypothetical containment of Tuesday 13:30–14:20 within Tuesday and Thursday 13:30–14:45. The latter occupies the room through 14:45 both days. The short group's students are free from 14:20 Tuesday and all Thursday. Preserve the unconfirmed status of the Biology seed case.

The following records describe the current representation.


Records
-------

| Record               | Identity                              | Owns                                                                                       |
|----------------------|---------------------------------------|--------------------------------------------------------------------------------------------|
| Section              | Section code                          | Course, registration, teaching assignments, workload and block          |
| SectionMeeting       | Section code and local number         | Meeting reference, faculty contribution, student participation and contact contribution    |
| Meeting              | Owner code and local number           | Time and space choices, component bell details, physical attendance overrides              |
| FacultyException     | Faculty and unordered meeting pair    | Specific overlap permission and reason                                                     |
| RoomException        | Room and unordered meeting pair       | Specific room sharing permission and reason                                                |
| Assignment           | Meeting key                           | Selected slot and optional room                                                            |
| PreparedMeeting      | Meeting key                           | Concrete domain, block, listings, effective attendees, reservations and preference facts   |

*   Create the ordinary meeting and its membership with the section in one operation. Supply defaults in the authoring API. Give meeting 1 exactly the same structure as meeting 2. An unscheduled section has no meetings and can still carry workload. Missing choices on an existing meeting are a scheduling problem.
*   Keep stable local numbers for selectors and exports. Keep the key distinct in type from a listing selector. A direct link to a meeting removes reference chains. Require at least one primary membership, compatible blocks and no repeated meeting within a section. Cross-listed sections have ordinary memberships. Set `meeting.cross_listed` only for explicit cross-listings with at least two registrations. Show this reason on each exported registration.
*   Store each physical fact once. Derive participants through memberships, retaining the origin of each contribution for explanations and authority. Deduplicate people and meetings before counting. A negative contribution from one section cannot erase a positive contribution from another.
*   Use typed alternatives where states exclude each other. For example, roomless, reserve a selected room and report a selected room without reserving it have three distinct meanings. Avoid a generic list of scoring rules to ignore.


Meeting keys and renames
------------------------

Each physical meeting has exactly one owning membership. Its natural key is the owning section code, a dot and that membership's local number, including `.1` for the first meeting. Use decimal numbers from 1 through 4294967295 without leading zeroes. Preserve gaps and never renumber surviving memberships on deletion or reordering. A bare section code selects the offering.

Keep a membership selector and a physical meeting key distinct even when their text coincides. If `CS 1400-02.2` refers to `CS 1400-01.1`, use the former to edit the second section's participation and the latter to assign the shared meeting. Renaming section 02 changes only its own selectors and any meetings it owns. Renaming section 01 changes the shared meeting key and the reference from 02, preserving 02's local number.

Apply the [transaction rename cascade](transactions.md) to direct and course-induced section renames. Rewrite owned meeting keys and all affected references atomically, including memberships, assignments, exception endpoints, preference and curriculum selectors, policy bindings and grants. Preserve the distinction between listing, membership and meeting references. Reject collisions or incompatible shared blocks in the resulting graph. Apply the same mapping to the score baseline and candidate, then regenerate prepared facts and validate placements. Dissolve or revise a join before removing its scheduling component. Transfer scheduling authority with a manager handoff while component identities stay fixed.


Faculty commitments
-------------------

Each membership contributes the section's assigned faculty by default. Allow no contribution or an explicit roster. Union contributions and any meeting-only attendees. Require explicit attendance review for shared meetings with different teaching rosters unless explicitly cross-listed. Cross-listed sections inherit the union of participating rosters by default. Keep teaching responsibility and placement authority independent of attendance.

Default all three effects on for each distinct attendee. Support independent overrides per meeting and person, subject to the preference invariant below.

*   **Availability** filters time choices using the ordinary window, explicit slot and blocked slot rules. Disabling the window check does not itself authorize a blocked slot.
*   **Occupancy** excludes simultaneous teaching against other bookings for that person. A faculty pair exception waives only that person's conflict for that pair. Preserve other instructors, unrelated bookings and all independent rules.
*   **Preference participation** includes the meeting in that person's preference roster. Apply it consistently to avoidance, patterns, day counts, room cover, switches, clusters, gaps, reciprocal requests and balancing. Recompute active requests and ranks from the resulting roster and original domains.

Meetings counted for one person's preferences must be mutually nonoverlapping. Validate this before solving. Require exclusion of at least one endpoint of a permitted faculty overlap from that person's preference roster. Keep exclusions stable when placements move apart. Removing a reservation must preserve the same invariant. Never infer an extra hard exclusion merely to make a preference roster valid.

Resolve workload for each section from its section override or course default. Divide by the full roster size for each unoverridden assignment. Replace individual shares independently with explicit credits, including zero. A known override remains known when the default is missing. Do not redistribute or constrain the sum. Report explicit workload overrides for review without scoring penalties. Meeting count, attendance, overlap, preference participation and placement have no effect on workload.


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

The current exact blocked-slot exclusion remains in force pending a separate decision on whether it can ever be waived. Dependent reservations, flexible containment and separate travel accounting are outside the initial design.
