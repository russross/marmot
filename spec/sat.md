SAT solver
==========

Containment keeps a time variable for each eligible member pattern. Each selected pattern implies the disjunction of compatible partner patterns. Equate corresponding room variables and use one absence variable for both components in coverage. Encode third-party conflicts against each component separately. See [meeting joins](meetings.md#meeting-joins-target).

[The SAT driver](../src/sat_solver.rs) minimizes the [score](scoring.md) by asking whether a timetable exists within successive violation budgets. Each probe solves a Boolean formula in conjunctive normal form (CNF). A model supplies assignments. An unsatisfiable formula rules out the tested budget under the constraints included in that probe.


Input and placement variables
-----------------------------

Use the complete [prepared job](solver.md#prepared-job). Section indices denote physical activities in this snapshot. Resolve shared meetings, merge reciprocal day-off requests, build faculty rosters and balance priorities before encoding. Supply symmetric hard conflicts, the slot overlap matrix, term blocks and unique options per domain. Keep original domains for scoring even where authority limits destinations.

*   Allocate T(s,t) for each eligible slot and R(s,r) for each eligible room. Separate choices avoid a variable per combination. For an ordinary movable activity require one disjunction over slots and pairwise exclusions. Repeat for a nonempty room domain. An empty room list represents roomless placement, so preparation must distinguish a missing required room from a roomless activity.
*   Supply complete, valid pins. Fix every choice of a pinned activity with unit clauses, including negative units for every unselected choice. A fixed absence selects nothing. An activity without slots cannot select a room. Count each fixed absence once in the reported level-zero score outside the budgets.
*   The worker also pins activities with room options but no authorized room. For other restrictions assert ¬R(s,r) or, if retaining that room at incumbent slot t is allowed, ¬R(s,r) ∨ T(s,t). A retained assignment remains optional.


Room occupancy
--------------

Two activities overlap only if both their term blocks and their slots overlap. Both encodings skip redundant direct exclusions for pairs already forbidden to overlap by a hard conflict. Exclude meetings without reservations from occupancy clauses. Use direct clauses for a room with any sharing permission, omitting only the authorized pairs for that room.

*   **Direct** groups activities by possible room. For every overlapping choice pair in room r add ¬T(a,x) ∨ ¬R(a,r) ∨ ¬T(b,y) ∨ ¬R(b,r).
*   **Proxy** (default) allocates O(r,t,block) for each possible occupancy. Add ¬T(s,t) ∨ ¬R(s,r) ∨ O for each user. For distinct overlapping occupancies of one room add ¬O₁ ∨ ¬O₂. This shares exclusions across all potential users. Two users of the same occupancy would force the same literal, so retain direct exclusions within a self-conflicting slot and block. Only the forward implication is needed because unused proxies can be false.


Violations and clauses
----------------------

[Criterion preparation](../src/sat_criteria.rs) splits rules by effective priority. [The encoders](../src/sat_encoders.rs) use a Boolean hallpass H for one chargeable violation. A forbidden conjunction implies H. A true H permits that outcome without requiring it, so a model can spend unused budget. Decode the actual choices and evaluate them with the ordinary scorer.

*   **Conflict** adds ¬T(a,x) ∨ ¬T(b,y) ∨ H for each overlapping pair. Emit each symmetric hard pair once and forbid its hallpass at level zero. A soft offering conflict shares one H across all pairs of physical meetings and slots. Omit impossible clashes. An unavoidable soft pair can force H directly. Hard clauses must still allow an endpoint to be absent during coverage recovery.
*   **Anti-conflict** collects targets sharing a term half with the source. Each target choice implies G, meaning some applicable target is placed. For each source slot t add ¬T(source,t) ∨ ¬G ∨ H ∨ T(target₁,t) ∨ … using only available exact matches. With no placed target G can be false. Merely overlapping the source does not satisfy the match.
*   **Avoidance** makes a penalized room or slot imply its hallpass. **Pattern matching** maps selected slots to indicators for (meeting day count, duration). Guard every pairwise indicator exclusion with the same H. Zero or one distinct pattern is free.
*   **Room count** links each faculty room indicator to the disjunction of its uses. Guard an upper bound on distinct rooms with one H, so exceeding the target by several rooms still costs one.
*   **Room switches** share one H per eligible pair and checked day. Require a common unpenalized option. For nearby nonoverlapping slots and differing rooms, negate the four choices and append H and positive slot literals for possible intervening classes. An assigned intervening class removes this pair's adjacency.


Enumerated preferences
----------------------

Project choices onto the facts a rule reads before generating links. Use pinned values directly. Include an empty contribution for an absence or a slot outside the checked days. Deduplicate equivalent patterns.

*   Days off use faculty teaching-day masks. Shared requests compare both masks and reuse faculty-day variables. Even spread retains each activity's checked-day mask to compare the largest and smallest positive daily loads.
*   For intervals, accumulate distinct nonoverlapping slot sets one activity at a time for each checked day. This assumes simultaneous teaching choices excluded by the enumeration cannot occur on that roster. Form clusters and classify occurrences using [all effective bounds](scoring.md#rules), including later priorities. Each short-cluster threshold gets its own daily waiver.
*   For each count table allocate as many hallpasses as the maximum count. Force the common minimum with units. A constant table needs no links. Otherwise negate each exact pattern, including its false bits, and append one additional hallpass per clause for each occurrence above the minimum. For counts 1 and 3, force H₁ and make the second pattern imply H₂ and H₃ separately.
*   For mixed blocks enumerate A plus full-term and B plus full-term separately. Enumerate rooms only for rules that read them. Run the ordinary half-term check and guard offending combinations with one shared hallpass per rule and priority. If a half always violates, replace the combinations with a unit. Violating both halves still costs one.


Prepared clauses and counters
-----------------------------

[PreparedCnf](../src/sat_prep.rs) builds the base once and appends criteria in priority order. Record each level's clause boundary, last variable and ordered hallpasses. Shared links first appear at the earliest level needing them. Clone and truncate to the requested prefix, restore its variable boundary and filter auxiliary maps before allocating probe counters. Rebuild only the budgets and add any assignment exclusions. Each call loads fresh Kissat state. Optional race mode runs default and plain configurations concurrently and cancels the other on a conclusive result.

For each included priority bound the sum of its hallpasses by k. Zero uses negative units. For k = 1 with at most 30 inputs use pairwise exclusions. A bound covering all inputs needs no clauses. Otherwise use the [bounded totalizer](../src/cnf.rs).

A leaf represents one true input. Each internal node propagates child thresholds and combines thresholds i and j to force parent threshold i + j. Keep only thresholds through k + 1. Forbid root threshold k + 1, or guard that exclusion with H for a room-count preference. Forward implications suffice because any assignment within budget can extend to the exact subtree counts.

The default clustered order keeps a criterion's hallpasses together. Group consecutive criteria with the same first participating activity, then greedily select the group sharing the most activity incidences with already selected groups. This places related inputs near each other in the tree. Original order and seeded per-priority shuffling change the tree without changing the bound.


Optimization and proof
----------------------

1. Probe level zero with no hard violations. For each subsequent level through the requested stop, retain earlier upper bounds and omit future budgets. Skip positive levels with no hallpasses.
2. Binary search first probes zero or the supplied minimum hint. The initial ceiling is the number of hallpasses. On UNSAT raise the floor past the probe. On SAT retain the model and lower the ceiling to the probe. Bisect until the bounds meet with a feasible model. Reuse that model when the last probe fails. Linear mode instead increments the bound until feasible.
3. Decode positive slot and room literals into a fresh schedule through ordinary placement. The worker checks the full score, including protected and personal rules and the incumbent ceiling for improvement. On rejection block the entire time and room truth vector with one clause and retry. Carry exclusions across probes so different auxiliary assignments cannot return the same timetable.
4. Distinguish a feasible checkpoint, a completed level and a proven prefix. A positive starting hint that succeeds leaves smaller budgets untested. An initial UNSAT rules them out. Extend the proof only while earlier levels are certified, the starting bound was zero or failed, and the decoded count equals the final bound including fixed absences. Skipped empty levels can extend an intact proof. Later improvements cannot fill a missing proof by themselves.

Only hard UNSAT without rejected models triggers [coverage recovery](solver.md). Rebuild with hard hallpasses forbidden and one absence literal per movable activity with slots. Add that literal to both applicable choice disjunctions and make it exclude every choice. Count only these absences. Start at one, double up to the movable count until feasible, tighten the ceiling to the actual omissions and bisect. Checkpoint admissible partial schedules separately from proving the minimum. This phase ignores soft budgets and hints.

For an encoding check, pin a complete timetable and fix earlier budgets to its scored counts. At each level the exact variable count must succeed and one less must fail whenever the count is positive. Compare decoded scores as well as feasibility, especially for shared violations, fixed absences and overlapping term blocks.
