Marmot roadmap
==============

This file tracks open project-wide work. Keep term-specific findings and decisions in the [Fall 2027 review](data/fall2027-review.md). Update both when priorities change or work closes.


First live scheduling round
---------------------------

Shared development began [December 15, 2026](doc/deployment.md#integration-handover). Preserve the live database and both administrators. UI integration starts December 17, 2026 against release `2026-12-16.3`. Document compatibility and migration steps for subsequent API changes.

*   **Hosted acceptance.** Start a fresh hosted chat with only the [skill URL](https://marmot.russross.com/llm/marmot-mcp/SKILL.md). Check document access, [MCP connection](spec/agents.md#hosted-mcp) and browser approval on disposable data. Direct HTTP reads alone do not exercise chat client access.
*   **Connect the UI.** Follow the [live guide](https://marmot.russross.com/llm/index.md) and [skill](https://marmot.russross.com/llm/marmot/SKILL.md). Test two editors, permissions, stale reviews, proposal reception, limited token issuance and revocation, saving a placement and reviewing solver candidates on isolated data. Keep unsupported team rosters readable. Collect precise examples for same-day and simultaneous-course constraints.


Cedar authorization transition
------------------------------

The storage 18 candidate includes stable meeting, join and placement references, named curriculum rules, cross-listing conversion, contained scheduling, workload allocation and prepared Cedar authority. Reviewed role configuration and expert policies are available in the candidate API. Release remains separate from the code change. Follow the [deployment procedure](doc/deployment.md#release-and-migration-procedure) and [client upgrade guide](doc/cedar-client-upgrade.md) before publishing.


Fall 2027 seed preparation complete
-----------------------------------

The [frozen seed](data/fall2027-review.md) is ready for department review. It preserves 453 historical assignments. The 14 remaining historical collisions, provisional meeting links, room capacities, roster questions, catalog decisions, bell rules and unmatched preferences belong to the chair review. Keep the historical reproduction check separate from scheduling with flexible tags.


Open design decisions
---------------------

*   **Borrowed rooms.** Preserve [late allocations](data/fall2027-review.md#borrowed-rooms) without treating them as general availability. Explore these and other options before choosing a design.
    *   The leading option is a placement override outside normal eligibility. Depending on run scope, give the solver only the locked pair (keep it or displace the section entirely), or only the regular choices (move the section and keep its historical placement as a reference). Avoid steering future schedules toward borrowed space.
    *   Alternatively, allow multiple sets of room and time combinations per section. SCI 4750-01 could use COE 118 only at MWF 11:00 or a selection of SET rooms at a wider range of times. Compare the cost of changing the current room × time model across preparation, scoring, editing and both solvers.
*   **Planning.** Defer course capacity targets. Revisit the temporary [student group projection](spec/input.md#student-groups) when full curriculum rules are defined.
*   **Curriculum scoring.** Evaluate the [curriculum proposal](doc/curriculum-design.md) against the [current scoring contract](spec/scoring.md). The proposal remains provisional.


Specification coverage audit
----------------------------

*   Search and scoring — verified depth-one displacement rejection, depth-two repair when a pinned room and movable time conflict coincide, score and occupancy restoration, and pin preservation in `src/search.rs`. Verified constrained warmup, quarter-distance fallback and whole-step undo. Compare incremental results against full rescoring in the interval and shared-day-off tests.
*   SAT — verified guarded zero, intermediate and full room bounds in `src/cnf.rs`. Verified interval and anti-conflict scoring parity, mandatory rooms on pins, retained room restrictions, hint validation against encoded occurrences, proof gaps, rejected candidate exclusion and coverage checkpoints through the final proof in `src/sat_prep.rs`, `src/sat_solver.rs` and `src/solver_worker/coverage.rs`. The SAT preparation tests also compare room encodings, ordering variants, mixed blocks and shared day links.
*   Entropy — verified independent v1 digest vectors, key ordering, duplicate paths and leaf crossings in `src/merkle.rs`. Verified native gRPC recovery, failed node and bulk verification, retained cache, change reports, fallback rounds and reporting failure in `tests/snapshot_sync.rs`. The publication tests in `src/sync.rs` cover stale roots and ordering. Browser tests in `client/client.test.ts` cover corrupt replies, failed fallback, retained verified state and reporting failures.
*   Transactions and server — verified invalid score lengths, duplicate keys, original receipt after later publication, reviewed swap after values revert, eligibility changes and removal of obsolete assignments in `tests/server_rpc.rs`. Verified single forwarded IP handling in `src/sync.rs`. The server and store suites cover restart, repair, receipts, session expiry and preference interval bounds. The development database retains the same published snapshot after updating the interval constraint.
*   Input and processed data — `src/transactions/projection_tests.rs` checks numeric bounds, meeting suffixes, attendee availability, explicit times, cascading invalidations and placement certificates. The transaction and server tests cover shared meetings, curriculum reduction, renames, blocks and deferred preferences.
*   Time slots and section refinements — `client/bell.test.ts`, `client/lints.test.ts` and `data/test_bell.py` check defaults, overrides, aliases, labs, day bands and findings. The frozen Fall 2027 seed uses 382 tagged domains and 93 exact times.
*   Authorization — `src/authorization/facets.rs` and `src/authorization/resources.rs` check distinct availability and meeting permissions, teacher and roster relationships and catalog changes. `tests/server_rpc.rs` exercises delegation and atomic publication.
*   API — `client/client.test.ts` covers remembered sessions, scope loss, subscriptions, draft ordering, inspection, placement and solver staging. `make -C client check` also checks the browser, local and hosted client types.
*   Solver — `src/server/solver_runs.rs` checks role limits, DFS admission, worker reservation, concurrent and later retries, operation expiry, stale generations, private progress, cancellation and candidate rejection. `tests/server_rpc.rs` runs the SAT subprocess against a partial placement and reads its checkpoint to check occupied rooms, destination authority and fixed absences.
*   Miscellaneous — `data/test_reports.py` imports the frozen seed into an isolated server, verifies domains and 453 assignments with 22 omissions, rejects mismatched roots and checks viewer and workbook identities. Solver comparisons use the same input fixtures in the SAT and search suites.
