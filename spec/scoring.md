Scoring
=======

An unplaced contained pair counts once. Each component keeps its own student conflicts. Exclude mutual conflicts. When a person attends both, count only the longer interval for their schedule preferences. See [meeting joins](meetings.md#meeting-joins-target).

A score is a vector of 50 violation counts, minimized lexicographically from level 0 through 49. Each unplaced activity adds one at level 0. Hard constraints must be satisfied in a complete feasible timetable. Curriculum levels occupy 0–9 and effective faculty preferences occupy 10–49. One violation increments its priority once unless a rule explicitly counts multiple occurrences. SAT hallpass budgets and incremental placement scores must describe the same violations. An activity fixed as unplaced contributes a constant at priority zero outside the variable hallpass budgets. Include that constant in reported scores and force every room variable for that activity false.

Placement domains
-----------------

For fixed prepared input, a criterion declares the complete set of activities whose placements it examines. It can compute its own violations using those placements and immutable prepared facts. Evaluation never reads another rule's penalties or an accumulated score. A domain is independent of which activities happen to be placed or currently violate the rule. The sections named in an individual explanation can be a subset.

Count physical meetings independently for preferences using the owner's filtered [preference roster](processed.md#preferences-and-rpc-results). Count an activity shared across listings only once for an attendee.

Index each criterion once under each member of its domain. A section's neighbors are the union of those domains with the section itself removed. For a move or swap, include every section placed, removed or displaced. Recompute each incident criterion once, plus the unplaced contributions of changed sections. Undo restores the previous placements and the same criteria. Speculation must return the applied delta and leave the original schedule intact. Changes to prepared facts require deriving the index again. Occupancy and eligibility are independent of this score index.

Rules
-----

| Rule | Domain | Violations |
|------|--------|------------|
| Unplaced | One activity | One if unplaced, including in a partial schedule. |
| Room occupancy | Activities using the same room | Forbid overlapping reservations except for [authorized pairs](meetings.md#space-and-partial-schedules). |
| Hard curriculum, faculty or sibling conflict | Two physical activities | Prohibit overlap. An exception removes only the named instructor's contribution. |
| Soft curriculum conflict | Union of both offerings' participating activities | Count one violation if any placed pair across the two sets overlaps. Use one SAT hallpass for all such combinations. |
| Anti-conflict | Source and target group | One if the source and at least one target sharing a term half are placed and no such placed target has the source's exact slot. |
| Avoid room or time | One activity | One when the selected room or slot belongs to the penalized set at this priority. A faculty-wide avoidance can produce several independent single-activity rules. |
| Match time patterns | Named activities | One if placed members use more than one pair of (number of meeting days, duration). |
| Days off | Owner's schedulable activities | One if the number of empty checked days differs from the requested count. |
| Same day off | Union of both teaching rosters | One unless each instructor has exactly one empty checked day and the days coincide. A reciprocal pair creates one scored rule. |
| Even spread | Owner's schedulable activities | One if the largest and smallest nonempty checked-day class counts differ by more than one. |
| Room switches | Owner's schedulable activities | For each checked day, count adjacent classes in different assigned rooms with gap at most the cluster gap and at least one common unpenalized room option. A third activity can affect adjacency. |
| Too many rooms | Owner's schedulable activities | One when distinct assigned rooms exceed the desired maximum. Roomless activities contribute no room. Derive the target by minimum room cover across applicable domains. |
| Clusters too short or long | Owner's schedulable activities | On each checked day sort meetings by start. Join successive meetings whose gap is at most the cluster gap. Duration runs from the first start to last end. Count durations strictly outside the requested bound, waiving one short cluster per day. |
| Gaps too short or long | Owner's schedulable activities | Count gaps between successive clusters strictly outside the requested bound. Empty and single-cluster days have no gaps. |

A preference spanning more than one block kind is checked against A plus full-term meetings and B plus full-term meetings. Each half uses placed synchronous activities, including roomless meetings, and an empty half gives no violation. A mixed-block request contributes one penalty at its effective priority if either half violates it. Derive the minimum room cover separately for each half. Use the same rule in balancing, placement review, search, and SAT. Single-block requests use the usual weekly evaluation and occurrence counts.

After balancing, group single-block short-gap, long-gap and long-cluster bounds by faculty, representative day mask and maximum within-cluster gap. For each observed interval, take the smallest numeric priority among strictly violated bounds of its kind. Equal ranks count once. Evaluate the minimum and maximum gap directions independently. A gap of 120 minutes with upper bounds of 90 at priority 25 and 120 at priority 15 contributes once at 25. A gap of 121 contributes once at 15. Two such gaps contribute twice. Each short-cluster request waives its own shortest cluster per checked day and counts the remaining clusters below its threshold.

Rust evaluates actual placements and SAT counts classified occurrences for a fixed day pattern at each priority. Bounds used for classification include all effective priorities, even in an early SAT probe. For a pinned complete placement, a budget equal to its exact count must be feasible and a budget one lower must be infeasible with earlier levels fixed to their actual counts. A full rescore rebuilds section and global scores from placements, including rules already violated by an all-unplaced schedule.

Preference balancing
--------------------

The balancing domain defaults to the criterion domain. A faculty-owned request samples the owner's full schedulable teaching roster for local entropy, even when evaluating the request reads only one placement. For a reciprocal pair, compute each owner's higher-ranked prefix separately, then join the prefixes and the shared requirement. Later ranks extend the joint prefix with the owner's own additional requests. Joint enumeration counts team-taught activities once.

Count feasible local schedules with room assignments as multiplicities. Compare surviving prefix counts to the original feasible population using exact ratios. Zero surviving schedules have infinite information cost. Sort by increasing impact, with deterministic owner and rank ties. Partition tiers contiguously across at most 40 effective levels, balancing expanded preference counts by minimizing summed squared deviation, then maximum deviation. A shared rule receives a common effective rank. Preserve authored order and stated ranks for inspection.
