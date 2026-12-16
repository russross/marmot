Solver integration
==================

The scheduling server handles registration, authorization, job preparation and routing. A standalone worker runs SAT, random search or depth-first search on its own machine. The worker has a separate credential and connects outbound through the server's native gRPC endpoint. It receives prepared jobs. Scheduling users connect to the server through the normal session API and submit ordinary drafts to save results. Engine details are in [search and DFS](search.md) and [SAT](sat.md).


Admission
---------

The client captures its verified root and either the exact current draft or an empty change list for a live run. A request names one worker and optionally an explicit set of physical activity keys. Workers advertise the engines and resource limits they support. A worker has one execution slot. A disconnected or occupied worker returns `UNAVAILABLE` or `RESOURCE_EXHAUSTED` respectively. Reserving the slot precedes preparation. The server releases it on rejection, disconnection or terminal completion.

Authenticate the user and verify the requested acting role. Resolve the captured root against the current publication. Return `ABORTED` if the root has already changed. Once captured, the problem remains independent of later scheduling publications. Authorize and prepare the draft with the ordinary before-value, facet, rename, eligibility, effective placement and displacement rules. Defer score checks on the intermediate draft. The solver's candidate must then satisfy the score policy on the combined edit. See [transaction review](transactions.md).

Require placement authority over at least one activity with an eligible authorized destination. Resolve activity and room grants through current delegation and closures. In the absence of an explicit activity list, a general run uses the activities in the caller's general placement scope. A caller can request personal rules, and a caller with only personal rights runs under those rules. Personal scope limits the submitted draft and result to the actor's own preference list and authorized activities they teach. General placement rights can be narrowed to personal rules. See [PersonalPlacement](authorization.md).

Validate the requested engine and limits against the worker advertisement. All scheduling users have a per-run memory cap of 96 GiB. The college acting role has a one-hour time cap. All other acting contexts have a 10-minute cap. A worker may advertise lower limits. The worker directory reports the effective caps for the requesting session. The college acting role can specify SAT stop levels and per-priority minimum hallpass hints. A scratch run retains the fixed placements. An improvement run uses the speculative placement as the incumbent. SAT improvement uses the incumbent score as an upper bound. Search and DFS start from its assignments. DFS requires an incumbent. Progress identifies the effective limits.


Prepared job
------------

Keep the prepared objective from the complete speculative graph. Include grouped curriculum rules even when only one of their meetings is movable. Check placement authority across all references to a shared meeting. Preserve activity blocks, room and instructor occupancy, cross-department criteria, and the full domains used in preference scoring. Freeze excluded activities at their exact effective assignments, including roomless and unplaced values. Limit every new room placement to an authorized room. Retain an incumbent in an otherwise restricted room only at its exact slot. These restrictions govern move generation and leave preference balancing, room-cover targets and common-room scoring based on the original prepared domains.

The wire carries prepared natural-key facts, the effective incumbent assignments, movable activity keys, allowed destination rooms, engine settings and score acceptance data. The worker resolves dense indices locally. It receives neither authored input records nor scheduling credentials or Cedar policies. General acceptance uses the protected prefix counts derived by the server. Personal acceptance also compares curriculum and each protected penalty on the edited objective. See [scoring](scoring.md) and [transactions](transactions.md).


Execution and observation
-------------------------

The worker uses a bidirectional stream for registration, jobs, progress, cancellation, completion and heartbeats. An attached service identity represents one worker connection. A replacement connection gets a new generation. Commands and responses identify their run, and only the active connection can complete a run.

The initiator, users on the transitive grant chains used for the run, and currently acting college administrators may observe and cancel. A college administrator can cancel another administrator's run. Only the initiator receives the candidate. Server-side checks apply to observation, cancellation and delivery. The server cancels an active delegated run when its relevant policy changes or its initiating session expires. An observation stream ending does not cancel the job.

Progress contains elapsed time, current and peak resident memory, effective limits, stage, current SAT priority and probe bound, completed and proven priority prefixes, and best admissible score where available. The Linux worker uses a separate process for each job. It samples resident memory, applies a process address-space limit and requests cooperative stop as time or memory approaches the budget. A retained checkpoint survives forced termination of that process. The worker stream carries no intermediate placements.

When enumerating alternatives, classify outcomes before emitting SAT links. Respect pins, including fixed absences. Include choices outside the checked days as empty contributions. Omit a table with no penalties. For a constant positive count, force only the required hallpasses at the original priority. For variable counts, encode the common minimum once and guard only the additional occurrences by pattern. A mixed-block preference still costs at most one violation. Skip SAT probes at positive priorities with no hallpasses. Trivial results do not indicate infeasibility.

Every terminal event reports a reason and may carry a candidate independently. Ordinary SAT returns a candidate once at least one priority level has completed. Coverage recovery can retain an admissible partial placement before its proof completes. A later interrupted probe can retain the earlier checkpoint or an admissible improvement. Search and DFS retain the best admissible candidate found, including partial placements or an admissible incumbent. Cancellation and resource exhaustion return the same checkpoint contract as completion. A disconnect ends the run. The server does not queue, reroute or persist solve jobs across restart. The worker reconnects after ending local work.

Completed statuses are retained in a bounded in-memory registry for reconnects. A retry uses the same operation ID and request. The server retains at most 256 running or completed entries and expires completed entries after 15 minutes as new requests arrive. Admission errors use ordinary gRPC status codes. A worker failure after admission appears on the run stream.


Automatic infeasibility diagnosis
----------------------------------

When SAT proves the selected meetings cannot all be placed under the hard constraints, automatically minimize the number of additional unplaced physical meetings within the same scope and limits. Keep pinned assignments and fixed absences unchanged. Distinguish a proof of infeasibility from an interruption, an engine error or a candidate rejected by score policy.

Use one absence literal per movable activity to relax its time and room requirements together. Absence forbids every time and room choice. Require every hard rule to hold on placed activities. Bound only the absence count, independent of soft scoring hints. Hold meetings without eligible times, required rooms or destination authority fixed. Keep fixed absences outside the bound. Increase the bound until feasible and then narrow it to the minimum.

Return the partial timetable through ordinary [candidate review](#result-staging-and-save) when admissible. Report the attained coverage, whether it is proven optimal, and any fixed absences separately. The fallback optimizes coverage only. Keep the ordinary score and save checks. Do not certify a full timetable or imply a particular omission is necessary.

For each omitted movable meeting, try every permitted room and time against that same timetable. Record displaced meetings and all applicable reasons, including fixed blockers. Explain missing options and hard matching requirements separately. Restore the timetable after every trial. See [diagnostic design](../doc/infeasibility.md) and [UI guidance](../doc/solver-interaction.md#presenting-a-partial-timetable).


Result staging and save
-----------------------

The server validates returned assignments under the captured draft's ordinary transaction rules, including the requested scope and score policy. It returns assignment edits relative to the submitted draft. For an activity renamed by that draft, the returned edit addresses the original assignment key so the transaction can cascade the rename once.

The public solver stream returns a candidate without staging. Explicit placement review and staging bind it to the current draft. The interactive terminal can stage automatically when its captured root and revision still match. A live solve opens a batch when the client has no draft. A changed root or draft, or a live solve over an existing draft, leaves the result available for explicit placement review. The user can inspect, edit, discard or save the resulting draft. Saving rechecks current authority, optimistic before-values, scope and scores in the normal transaction path.
