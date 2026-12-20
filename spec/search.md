Search and depth-first search
=============================

For containment, enumerate complete pairs of compatible patterns in one room. A move records both components, evicts both members of any displaced pair and restores the entire change on undo. A pin on either component protects both. See [meeting joins](meetings.md#meeting-joins-target).

Both engines minimize the [lexicographic score](scoring.md) on one immutable [prepared job](solver.md#prepared-job). Random search alternates deliberate disruptions with greedy improvements. Depth-first search (DFS) looks for an improving sequence of bounded length. Neither engine proves optimality or infeasibility.


State and moves
---------------

In [solver.rs](../src/solver.rs), a section index identifies one physical activity. A schedule holds one optional slot and room per activity, occupants by room, penalties by criterion, scores by activity and the global score. Activity scores attribute a shared penalty to its participants. Summing them would double count shared penalties.

Start with consistent placements, occupancy and scores. The hard conflict lists must be symmetric and the criterion index must cover every activity a rule reads. Generate destinations from the product of eligible slots and rooms, using a single roomless choice for an empty room list. Apply destination restrictions to each pair. Skip the current assignment. An empty slot domain leaves no move.

A move removes the old assignment, unplaces every conflicting occupant and installs the destination. Check both term blocks and slot overlap. A protected hard conflict rules out the entire slot. A protected reservation rules out just that room for conflicting reservations. Retain every sharing occupant during moves and undo. Display-only locations never displace or block occupants. Pins protect both assigned and absent activities. Displacement can leave several activities needing repair. Hard anti-conflicts are scored during exploration and checked again before accepting a candidate.

Record removals and additions in order. Reevaluate the union of incident criteria once per move and account for changes in placement status. A speculative trial temporarily changes assignments and occupancy, compares fresh penalties with cached penalties and reverses the edits without updating the caches. A committed move updates the caches and keeps a log for undo. This permits testing many destinations without copying a schedule or rescoring unrelated activities.


Construction and greedy improvement
-----------------------------------

[The worker](../src/solver_worker.rs) starts improvement runs from the incumbent. Scratch search runs a one-second warmup, falling back to the starting schedule if construction returns nothing. [Warmup](../src/search.rs) repeats the following steps within its budget.

1. Start with the pins alone. Count currently conflict-free destinations for each unplaced movable activity. Skip zero counts and choose the smallest positive count.
2. Draw a uniform ordinal and find that destination in a second scan. This avoids storing the full choice set. Place without displacement and recount. Stop when no activity fits.
3. Climb only if the construction ties or beats the best pre-climb score seen in this warmup. Retain the best post-climb schedule, including partial schedules. A zero score ends warmup.

Climb repeatedly commits the best strictly improving single move found. Scan activities in descending local score order, skipping protected activities. Stop at zero or when the current best gain exceeds the remaining local score. This pruning uses the penalties attributed to the moving activity as an estimate of recoverable cost. Evaluate the actual global delta, including displacements, before selecting a move.


Random walk
-----------

A walk keeps a home score, a stack of move logs, the number of moves in each forward step and a taboo list beginning with the permanent pins. Distance counts forward steps still on the stack. Keep the best schedule separately so retreat and restart cannot lose it.

*   At home always advance. Else advance with probability (50 + bias) percent or undo one entire step. The default bias sweeps between −10 and +10 in increments of 0.125 on elapsed-second updates.
*   Group legal moves by the moving activity's first nonzero priority, starting at the first level worse than the known optimum prefix or just beyond that prefix. Try groups in priority order with a fair coin each. Within the first selected group choose an activity uniformly, then a destination uniformly. If every coin fails, choose uniformly across all moves.
*   Protect the chosen activity, apply the move even if it worsens the score, then climb with all current protections. Together these moves form one step. Undo reverses its logs and releases its one temporary protection.
*   On a new global or home improvement, optionally repeat DFS to improve it further. Establish a new home by discarding the path and temporary protections, restarting the bias and resetting the stagnation timer. Keep permanent pins.
*   When blocked away from home, retreat to one quarter of the distance rounded down. At this point check stagnation. Defaults allow five minutes at a globally best home or two minutes elsewhere. On expiry run another warmup from pins or, in fallback mode, use the retreat position as home. A blocked walk at home ends.

The worker considers the starting schedule and reported walk states for its best admissible checkpoint. The walk's own score comparisons can favor a state that fails the worker's acceptance checks.


Bounded DFS
-----------

Standalone DFS requires an incumbent and positive depth. Random search uses depth zero to disable its DFS phase. Both use the same traversal with the current taboo list.

At depth limit D, explore paths of one through D explicit moves. At each node consider only unprotected activities with a nonzero local score. An interior move may displace unprotected activities or worsen the score. Protect its mover for the rest of that branch, compare the resulting score with the best found at any depth, recurse, then undo and release the mover.

On the last move forbid all displacement. Skip an activity if subtracting its entire local score from the current score cannot beat the best found. Use speculative deltas for the remaining leaves. Store only the best strictly improving path and replay it after unwinding. For example, depth two can move a penalized class into an occupied room and then reassign the displaced class without another eviction.

Standalone DFS offers a checkpoint after each pass and starts another pass only after improvement. Within a walk, repeated passes extend the current step before rehoming. A failed pass says only that this restricted traversal found no improvement.
