Transactions
============

The repository design in `spec/authority.md` revises authorization against a prepared snapshot. The current contract below remains in force until migration.

Current optimistic write contract
---------------------------------

A CommitRequest carries a nonempty operation ID, term, ordered changes and optional solve metadata and score review. Each change supplies whole canonical before and after Record values, either of which may be absent, and a rename flag. Require unique touched keys. Creates expect absence and deletes expect the original value. Compare the registration and its teaching roster, each membership, and each physical meeting as separate whole records. Apply the [meeting rename rules](meetings.md#meeting-keys-and-renames) before validating the prospective graph. A preference list and an availability record each compare as a whole. Placement presence and each assigned activity have separate keys. Removing the placement requires removing its assignments in the same transaction and discards its solver metadata.

Serialize writers through SQLite BEGIN IMMEDIATE. Resolve an authenticated exact retry from the durable receipt, returning the original root even if newer roots exist. The receipt binds the original account, requested acting context, and request bytes. Account renames cascade to receipts. Deleting an account leaves a reserved operation ID without an owner, so an account created later under the same name cannot claim it. Reject reuse with a different request. Compare before-values with committed values. Value equality permits a change away and back. A snapshot root identifies the preview base and imposes no global CAS. Expand renames against the prospective state, compare source and destination, and cascade current references while preserving other fields. Validate the complete resulting state, including collisions for swaps and moves. Initial placement creation expects absence. An eviction must be explicit.
A scheduling change with identical before and after records checks a precondition without editing that record. Apply the comparison under the same writer lock as the other changes. Read preconditions do not broaden the set of edits that requires authorization.
Resolve stable meeting, membership, and assignment targets under the writer lock against the same committed records used for before-value checks. An exact retry is resolved from its receipt before looking up an ID in the current snapshot.



Prepare and hash before writing. Commit the full record delta and operation receipt atomically. Publish only after durability under the same writer lock. A failed group changes nothing. Projection of an obsolete assignment leaves its stored before-value available for repair. After a lost reply, retry the identical request with the same ID. A conflict requires a new review before changing before-values.

Placement review contract
-------------------------

Evaluate commit checks at the same serialization point. The RPC implements whole-record comparisons, final-state validation and reviewed score deltas. Cedar enforcement checks explicit facets and effective placement changes. An optional reviewed eligibility digest binds the relevant input relationships.

1.  **Authorized?** Derive every logical write from base and candidate, including each displacement, ownership transfer and policy edit. Check Cedar under the prior committed policy. In a combined edit, reprepare the proposed authorized inputs before evaluating the placement effects.
2.  **Correctly scoped?** Match expected assignments and exact reviewed write set, including the old and new occupancy of roomless or cross-listed meetings. Recheck eligibility, hard conflicts and destination occupants. Reject newly required evictions. For an operation promising unchanged reviewed inputs, also compare the complete relationship sets and values it promised, including new members. A faculty transfer or cross-list edit can change the scope. Use actual stored assignments for optimistic repair.
3.  **Correct score delta?** On the currently prepared problem, compare the projected base and candidate placements. Take the union of criteria incident on all moved or displaced activities, recompute before and after, and include unplaced contributions. Compare the promised effects with the preview (the vector by priority, and individual violations if promised). Discover domains and applicable criteria anew, so a new rule participates. Evaluate any whole-placement score guard separately. When inputs also change, project the old assignments under the new objective as the placement baseline.

Accept only if all required checks succeed. An unrelated edit can coexist with a move if the reviewed guarantees still hold. Return enough detail to distinguish permission, stale values, unexpected displacement, invalid placement and changed score effect. Search and interactive editors share placement dependency semantics. Cedar evaluates authorization.


A score review supplies exactly 50 signed counts in priority order, computed as candidate minus baseline. An optional eligibility digest requires the same relevant inputs under the proposed graph. Rebuild the baseline from proposed inputs and stored assignments, applying the same rename cascade to baseline and candidate. First placement uses the all-unplaced baseline under those inputs. A delta mismatch aborts the transaction and identifies differing priorities. A reviewed change may improve, preserve, or worsen the score. A user invoking the solver reviews its proposed assignments in the same uncommitted change set used for manual edits. The server applies the user’s authorization and ordinary transaction rules to the submitted set. The server currently computes both scores in full using the canonical prepared projection.


Department placement window
---------------------------

College policy selects the protected priority prefix and its baseline. A prefix of 10 protects priorities 0 through 9 inclusive. A prefix of zero disables the guard. Compare the scores lexicographically over the protected levels in ascending priority order. Equal totals pass, including when individual conflicts at the same priority change. At the first differing level, a decrease passes and an increase fails. Levels 10 through 49 may worsen under a prefix of 10.

*   **Department drafting.** Protect placement changes on the edited objective. Project the committed assignments onto the proposed inputs and compare that placement with the final placement on those inputs. Input-only edits establish a new baseline.
*   **Limited editing.** Score the committed inputs and assignments and compare them with the final score on the proposed inputs and assignments. The guard covers input-only edits, combined edits, and placement creation or removal.

When a placement is absent, use its all-unplaced score. Apply the selected guard even when the caller omits a score review. PersonalPlacement applies an additional comparison on the edited objective to protect other faculty's penalties and the curriculum score. The server defers score checking on the intermediate draft submitted for a solve and applies the selected guard to the returned candidate and again at commit.

Resolve the effective placements of activities before and after the entire transaction. Check authority over each actual move or displacement, including an activity projected as unplaced because an input change invalidated its assignment. A department cannot invalidate another department’s placement by changing a tag, roster, or listing link. Reject an unreviewed displacement. Changing a peer’s score without changing its placement is permitted within the score guard. A college administrator can review and submit a restricted change under college authority. Recheck room occupancy, active delegation, locks and guards at commit against the current state.


Reviewed eligibility
--------------------

The eligibility digest uses the same Merkle encoding as the snapshot over a transaction-local set of leaves. Start with every assignment key the transaction explicitly touches. Include the term record and traverse whole-section aliases, additional meetings, shared ownership links, room exceptions and faculty overlap exceptions in both directions. Include the authored and prepared section records for that connected set. Include the availability records of the faculty on those sections and the room, slot and tag records referenced by the authored and prepared sections. Both authored and prepared records retain their [canonical snapshot paths](entropy.md#path-grammar). Leaves for missing optional input records are absent. A newly added linked section or availability record changes the digest. A newly edited record outside this dependency set can coexist with the move.

The browser captures this digest alongside its score delta. The server recomputes it on the proposed graph at commit and reports an optimistic conflict if it differs. The digest also binds the prepared conflict and anti-conflict records incident on the touched activities and their linked listings. It includes the domains of their scoring rules, hard-conflict neighbors, the prepared preference lists of affected criterion owners, and assignments and eligibility inputs in that neighborhood. The server still checks occupancy and computes the actual score delta separately.


Public client drafts
--------------------

The [client](api.md) stages locally, including single writes. Normalize instructor link and unlink to a full section roster. Preserve optimistic before-values. A placement review permits staging its exact accepted candidate. To submit a batch require the same session's accepted whole-draft review object and unchanged local revision. On an ambiguous outcome permit only an exact retry with the original handle. These client checks supplement the server's independent commit checks.


Proposal transfer
-----------------

A proposal transfers the contents of an uncommitted scheduling draft. Include format version, term, base root, optional description and speculative identity, selected [read receipts](queries.md#read-receipts), resolved changes with original whole before-values and proposed after-values, reviewed effects and a checksum of the canonical payload. Preserve absence, renames, exact physical keys and explicit displacements. Exclude credentials, operation IDs and session-local handles. Never rerun a selection to choose mutation targets at the receiver.

1.  Verify format, integrity and term. Replay the optional exploration preconditions together on the receiving client's current verified snapshot. Return all discrepancies. The base root describes provenance and does not require global equality.
2.  Compare the captured before-values and evaluate the concrete edits as an ordinary draft under the receiver's actual principal and role. Report any changed effects. Keep the evaluation on the same snapshot as phase one or repeat validation. Stage only the reviewed edits, preserving any unrelated open draft. A failed import cannot leave a partial draft.

The library permits an explicit decision to proceed despite a failed exploration check. This waives only the caller's optional read conditions. It never bypasses ordinary validation, authorization or before-value checks. Follow the [UI guidance](workflows.md#receiving-proposals) for interactive use.

After adoption the user owns the ordinary draft and may edit, discard or explicitly review and commit it. Exploration checks end at adoption. Receipt, validation and staging never publish. Use the existing scheduling commit, concurrency checks and retry rules without a second transaction type or a server-side proposal approval privilege.
