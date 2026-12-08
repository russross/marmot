Transactions
============

Current optimistic write contract
---------------------------------

A CommitRequest carries a nonempty operation ID, term, ordered changes and optional solve metadata and score review. Each change supplies whole canonical before and after Record values, either of which may be absent, and a rename flag. Require unique touched keys. Creates expect absence and deletes expect the original value. One section record currently includes its faculty, rooms, times and listing relationships. A preference list and an availability record each compare as a whole. Placement presence and each assigned activity have separate keys.

Serialize writers through SQLite BEGIN IMMEDIATE. Resolve an exact retry from the durable receipt, returning the original root even if newer roots exist. Reject reuse with a different request. Compare before-values with committed values. Value equality permits a change away and back. A snapshot root identifies the preview base and imposes no global CAS. Expand renames against the prospective state, compare source and destination, and cascade current references while preserving other fields. Validate the complete resulting state, including collisions for swaps and moves. Initial placement creation expects absence. An eviction must be explicit.

Prepare and hash before writing. Commit the full record delta and operation receipt atomically. Publish only after durability under the same writer lock. A failed group changes nothing. Projection of an obsolete assignment leaves its stored before-value available for repair. After a lost reply, retry the identical request with the same ID. A conflict requires a new review before changing before-values.

Placement review contract
-------------------------

Evaluate commit checks at the same serialization point. The RPC implements whole-record comparisons, final-state validation and reviewed score deltas. Cedar enforcement and optional reviewed input relationship expectations are targets.

1.  **Authorized?** Derive every logical write from base and candidate, including each displacement, ownership transfer and policy edit. Check Cedar under the prior committed policy. In a combined edit, reprepare the proposed authorized inputs before evaluating the placement effects.
2.  **Correctly scoped?** Match expected assignments and exact reviewed write set, including the old and new occupancy of roomless or cross-listed meetings. Recheck eligibility, hard conflicts and destination occupants. Reject newly required evictions. For an operation promising unchanged reviewed inputs, also compare the complete relationship sets and values it promised, including new members. A faculty transfer or cross-list edit can change the scope. Use actual stored assignments for optimistic repair.
3.  **Correct score delta?** On the currently prepared problem, compare the projected base and candidate placements. Take the union of criteria incident on all moved or displaced activities, recompute before and after, and include unplaced contributions. Compare the promised effects with the preview (the vector by priority, and individual violations if promised). Discover domains and applicable criteria anew, so a new rule participates. Evaluate any whole-placement score guard separately. When inputs also change, project the old assignments under the new objective as the placement baseline.

Accept only if all required checks succeed. An unrelated edit can coexist with a move if the reviewed guarantees still hold. Return enough detail to distinguish permission, stale values, unexpected displacement, invalid placement and changed score effect. Search and interactive editors share placement dependency semantics. Cedar evaluates authorization.


A score review supplies exactly 50 signed counts in priority order, computed as candidate minus baseline. Rebuild the baseline from proposed inputs and stored assignments, applying the same rename cascade to baseline and candidate. First placement uses the all-unplaced baseline under those inputs. A delta mismatch aborts the transaction and identifies differing priorities. A reviewed change may improve, preserve, or worsen the score. A user invoking the solver reviews its proposed assignments in the same uncommitted change set used for manual edits. The server applies the user’s authorization and ordinary transaction rules to the submitted set. The server currently computes both scores in full using the canonical prepared projection.
