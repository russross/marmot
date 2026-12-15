Meeting rule audit
==================

The [meeting specification](../spec/meetings.md) defines the accepted design. This audit records the design rationale and acceptance checks. References to prior behavior describe the starting point for the review.


Catalog of effects
------------------

The following inventory separates current behavior from possible extensions. Each row asks what would change if one fact were removed while every other fact stayed fixed.

### Placement and resources

| Fact and scope                  | Default and proposed control                                                                   | Effect on solving and scoring                                                                   |
|---------------------------------|------------------------------------------------------------------------------------------------|-------------------------------------------------------------------------------------------------|
| Scheduled activity              | One placement per meeting. Omit the meeting for asynchronous work.                             | Each missing placement costs one at level 0 and one omission in coverage. Sharing costs once.   |
| Calendar footprint              | Inherit the common term block. Use the selected days and half-open interval.                   | Drives every overlap, day, duration and block check. Opposite halves and touching times fit.    |
| Time eligibility                | Expand slot selectors. Narrow to a single slot when fixed.                                     | Limits destinations. No slots leaves an unplaceable activity. Bell suggestions are advisory.    |
| Room choice                     | Select from allowed rooms or declare roomless.                                                 | Missing required rooms prevent placement. A roomless class can still consume time.              |
| Room reservation                | Reserve the chosen room. Proposed display-only location retains eligibility and assignment.    | Dropping the reservation removes both blocking and eviction in that room, including by others.  |
| Physical attendance             | Inherit assigned faculty. Allow an explicit subset, empty set or additional attendees.         | Each distinct attendee normally contributes availability, exclusivity and preferences below.    |
| Availability per attendee       | Check ordinary windows and hard blocks. Preserve explicit-slot treatment.                      | Filters choices before solving. Exact slots bypass windows today. Exact hard blocks still win.  |
| Faculty reservation             | Prevent simultaneous use of each attendee. Retain narrow pair exceptions.                      | Adds hard edges against other meetings. Removing attendance frees the person against everyone.  |
| Student attendance in section   | Distinct required meetings of one offering exclude each other.                                 | Hard edges survive empty attendance and curriculum opt-outs. Optional participation is new.     |
| Room and time dependency        | Independent choices today. Allow a restricted set of combinations if evidence requires it.     | A borrowed room valid at one time must not become available at every regular time.              |
| Relationship between meetings   | Independent unless sharing one placement. Proposed explicit containment for unequal lengths.   | Positive requirements need a relation. Removing a conflict only permits coincidence.            |

A slot with different dates needs accurate date information. A blanket exception for a weekly pattern also frees weeks when people really do attend. Likewise, alternating instructors on Tuesday and Thursday need separate patterns or a day-specific attendance relation. Use separate meetings when the days can move independently. Keep calendar precision as an extension point.

For shared attendance, let each membership contribute inherited instructors, no instructors or a specified set. Union contributions and include any meeting-only staff. Keep the current requirement to review a shared roster when assignments differ. Show the resolved union before approval. An instructor appearing twice gets one booking. Keep availability and exclusivity tied to attendance by default. A waiver for a particular pair leaves both availability checks and conflicts with third parties intact. A separate waiver of availability would need its own decision about hard blocks.

### Student time and accounting

| Fact and scope                      | Default and proposed control                                                           | Effect of exclusion                                                                           |
|-------------------------------------|----------------------------------------------------------------------------------------|-----------------------------------------------------------------------------------------------|
| Curriculum conflict participation   | Include each membership in its offering's occupied time.                               | Remove its pairs from hard exclusions and grouped soft costs. Preserve other memberships.     |
| Anti-conflict source                | Today an explicit source selects one meeting independently of curriculum.              | An excluded source cannot require a match. Explain an explicitly selected inactive source.    |
| Anti-conflict target                | Today all selected meetings can match. Proposed default follows student participation. | An excluded target neither triggers nor satisfies a match. Recompute the eligible group.      |
| Registration choice                 | Count distinct primary offerings, including unscheduled ones, with course override.    | Affects curriculum discounts across the course. Extra meetings never add choices.             |
| Contact minutes                     | Count weekly minutes per membership. Allow exclusion.                                  | Changes section totals and lints. Component bell checks can still apply.                      |
| Room demand                         | Review combined seat caps of distinct primary listings for shared meetings.            | Capacity is advisory today. A student using a shared booking can still need a seat.           |
| Teaching credit                     | One total per primary section. Current client divides it evenly among assigned staff.  | Affects workload reports and range warnings. No placement penalty or eligibility change.      |
| Registration and export             | Retain the listing and its meeting rows, even for a shared placement.                  | Changing a reservation or credit never deletes a registration or hides its published times.   |

The accepted student controls cover required attendance within the offering, plus participation in external conflicts and exact-slot matching. Default all three on. A single “students free” preset can turn off all three. Keep a way to exclude external pressure while retaining attendance within the offering. If only one membership opts out, filter before resolving shared keys. A meeting still selected through another eligible membership remains a candidate. A direct selector must identify the membership whose participation it uses.

[Current anti-conflict expansion](../src/transactions.rs#L1067) uses the full meeting set, independent of [curriculum filtering](../src/transactions/meetings.rs#L144). Making one control affect both changes behavior. A source with no placed eligible target incurs no penalty today. If an excluded target was the only exact match and another eligible target is placed at a different time, exclusion can **increase** the score or break a hard rule. An empty group is inactive. Keep explicit requests visible with a diagnostic. Exact matching requires the same slot, including days and duration.

Apply course and program rules before expanding participation. One or more overlaps still cost once per soft offering pair. Reject a hard conflict that requires a shared meeting to avoid itself. Excluding a membership from one offering leaves the other offering's conflicts intact. A pair exception removes only the named reason. Keep every independent hard reason and any applicable soft rule.

The initial design retains equal division. A future extension could use explicit amounts per credited instructor if the equal split is insufficient. Preserve unknown versus zero and reconcile allocations to the section total. If a chair needs a breakdown by component, add an optional meeting reference to an allocation within that section. A boolean on the physical meeting cannot express two independently credited sections, an uneven split or an unscheduled assignment. Splitting a lecture into three components must never triple its workload.


Faculty scoring audit
---------------------

Default to one preference roster per instructor drawn from attended meetings. Allow a specific attendee to be omitted from preference accounting while still reserving that person. Keep at most one endpoint of an allowed overlap on that person's roster. The [balancer](../src/faculty_preferences.rs#L512) assumes nonoverlapping times there, as do sequence-based criteria. Keep the exclusion stable when placements move apart.

| Preference family                     | What removing one meeting changes                                                                       |
|---------------------------------------|---------------------------------------------------------------------------------------------------------|
| Avoid a time or room                  | Drop applicable per-meeting penalties. Rebuild preferred room annotations used in switch scoring.       |
| Match time patterns                   | Remove its day-count and duration pair. Fewer than two meaningful targets makes the request inactive.   |
| Day off and reciprocal day off        | Recompute occupied days for each person. Count the reciprocal request once.                             |
| Even spread                           | Recompute daily counts, ignoring empty days. Removing a meeting can make the remaining days less even.  |
| Room switches                         | Rebuild adjacency and common unpenalized room tests. Removing a middle class can create a switch.       |
| Minimize distinct rooms               | Recompute both rooms used and minimum feasible cover. A roomless meeting supplies no room.              |
| Cluster lengths and gaps              | Rebuild intervals, bridges, shortest-cluster waiver and grouped bounds. Removing a bridge can add gaps. |
| Preference activity and balancing     | Recheck possible violations, local schedule counts, room multiplicities, joint prefixes and ranks.      |

A displayed location can matter to a teacher who travels there even when another meeting reserves it. Keep room preference participation independent of room exclusivity. If fictitious locations become necessary, distinguish whether the person visits a room from whether the person is busy. Decide explicitly whether that event interrupts adjacency. Avoid separate switches for each scoring algorithm until a real case requires distinct facts.

An exclusion changes the population used to balance even unrelated requests. Rebuild from the effective rosters and original domains before applying job restrictions. Preserve mixed-block evaluation, occurrence counts, priority grouping and reciprocal rules. Never subtract the old penalty after scoring.


Cases that distinguish mechanisms
---------------------------------

*   **SI.** Default to no attending faculty and no section contact contribution. Keep the SI bell check, student time and room reservation. No new registration or workload. A named leader could attend without acquiring teaching credit.
*   **Shared lecture with separate labs.** One lecture, two memberships, two labs. Each lab conflicts with the lecture. The labs can coincide if resources permit. Count each teacher once at the lecture, count students from both sections for capacity and retain independent workload.
*   **SE 4990 and UXD 6650.** Keep the [approved exception](../data/fall2027-review.md#L89) for one person and pair. Both meetings still reserve their own rooms and exclude a third class for that person. Suppress SE 4990 for that person's preferences only.
*   **Daily research booking.** Confirm whether a listed instructor attends at all, attends only some days or can supervise one specific concurrent class. Those answers require different effects. The [seed review](../data/fall2027-review.md#L24) does not settle them.

### Shorter class inside a longer booking

The closest seed example is [BIOL 4310](../data/fall2027-seed.csv#L433), Tuesday and Thursday 13:30–14:45, and [BIOL 6910](../data/fall2027-seed.csv#L470), Tuesday 13:30–14:20. Both rows list SET 501 and the same instructor. That is 50 shared minutes on Tuesday if they actually meet together. The supplemental roster and reason for overlap remain [unconfirmed](../data/fall2027-review.md#L126). No seed exception follows from the example.

For a confirmed case, keep two time patterns. Preserve each group's own student conflicts, exact-slot behavior, minutes and credit. A Tuesday class starting at 14:20 can fit the short group's schedule. The instructor and room stay busy until 14:45. A Thursday-only clash affects only the longer group. Check combined seats during the common portion.

The accepted policy uses the first approach. The second remains an alternative for future consideration.

1.  **Reserve both and allow only this pair to share.** Fix both domains to their reviewed times and room. Waive the common instructor conflict for the named pair and count the longer booking for that person's preferences. Add a pair-specific room exception. Even with the longer meeting unplaced, the shorter still protects its instructor and room against third parties. Both placements must retain the approved relationship if their domains change.
2.  **Have the shorter rely on the longer reservation.** Require a placed host whenever the shorter is placed, with same room, compatible blocks, covered days and intervals, and coverage of each borrowed instructor. Require equal starts for this particular preset. Preserve any additional instructors of the shorter class. Removing the host must also remove or reject the dependent placement. This adds a dependency to moves, pins and coverage.

Singleton domains fix the relation only when both meetings are placed. Without either safeguard a coverage solve could omit the longer meeting, retain the shorter and put a third class in the same room. Use unrestricted display-only locations only when the meeting truly has no claim even on its own.

The first design preserves independent placement but needs pair-aware occupancy. A SAT proxy shared by every user of a room and slot loses the identity needed for a pair waiver. Use direct exclusions for affected room groups, retaining all third-party exclusions. Search must retain both occupants and consider all of them for displacement. The second design needs implication clauses, joint placement checks and move generation that can reach valid combinations. Neither an anti-conflict nor pattern matching ensures containment.


Acceptance checks
-----------------

1.  Preserve existing single-meeting, unscheduled, shared, alias, SI and pair-exception results through authoring, persistence, reload, publication and export. Check prepared domains and scores as well as visible rows.
2.  Toggle one contribution at a time. Include two independent reasons for the same conflict, one teacher on two memberships, a nonteaching attendee, an explicit blocked slot and a shared meeting excluded by only one listing.
3.  Exercise anti-conflicts with an excluded source, an excluded sole target, an excluded sole match plus a mismatch and a target reached through two memberships. Check hard and soft outcomes.
4.  Try both placement orders, a third occupant, either booking absent, a protected occupant, a back-to-back interval and opposite term halves. Compare editor projection, search displacement and undo, direct and proxy SAT, coverage and blocker explanations.
5.  Compare incremental and fresh scores for lost adjacency, changed minimum room cover and a split cluster. Pin the same placements in SAT and check the exact score budget and one lower. Verify revised ranks and invalidated certificates.
6.  Attempt a forged preset, an extra effect in a valid preset, a cross-department edit without authority and a later edit that breaks containment. Reject the unauthorized change atomically.
7.  Rename a shared meeting's owner and a referencing section separately, then exercise a course rename. Verify the first meeting's explicit `.1` key, sparse local numbers, assignments, exceptions, selectors and grants. Reject a collision or incompatible block change without publishing any part of the rename.
