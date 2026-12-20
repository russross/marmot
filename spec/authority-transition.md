Cedar transition plan
=====================

Implementation plan for the [authorization target](authority.md). No production schema change is authorized by this plan alone. Preserve the current evaluator until a complete replacement passes the release gates. Land and test independent pieces against isolated databases. The first deliverable is an end-to-end teaching assignment edit on a prepared snapshot.


Implementation status
---------------------

Storage 13 converts registration aliases to ordinary sections with explicit cross-listings, derives listing ownership from courses and identifies anti-conflicts by department, program and rule name. Existing teaching rosters carry optional individual allocations. Storage 9 records the scheduling department and storage 10 assigns stable member and join IDs. Storage 11 adds per-member selectors for exact intersections. Storage 12 gives each former shared participant its own copy of the initial requirements. Existing independent components can join and separate without losing their options. Storage 13 adds explicit contained participation. Storage 14 places join IDs, managing departments and cross-listing designations in a separate SQLite table. Storage 15 records join membership by stable meeting ID. Storage 16 binds durable assignment rows to a stable meeting or join ID, with the original selector retained for unresolved historical placements. Storage 17 refers to the scheduling component by its meeting ID. The wire meeting and membership records still carry selectors and the existing fields. Published selectors remain the spelling used by the current solver and query views. Join scheduling metadata is stored separately from each authored component. Storage 18 adds reviewed named groups, role definitions, role assignments and expert Cedar policies.

Group assignments expand to ordinary grants during a reviewed configuration write. Expert policies validate against the shared scheduling schema and reference the prepared graph. The current schema 10 evaluator shares scheduling policies across grants and uses determining permit IDs to enforce selected sources. The WASM cache prepares the grant book, schema 10 Cedar entities and resource index on verified load and replacement for single-action scheduling inspection. It discards the temporary decoded records. Draft previews, scheduling commits and solver admission reuse prepared authority. Credential requests use a separate static Cedar policy over authenticated account facts. Typed request context carries proposed scope facts and the requested administrator mode. Cedar checks that mode against committed administrator membership; dependent session limits continue to exclude administrator mode. Term and department entities carry stored closure state, and Cedar applies the closure forbid to the operation’s authority department. Prepared Cedar grant entities carry recipient, issuer, scope and source references without adding containment between grants. Cedar checks committed faculty membership when issuing local peer and preference appointments. The server selects the issuing source from one decision’s determining permits and requires an explicit source when several qualify. Publication validates issuer chains and compiles inherited constraints into each delegated permit. Checks borrow the graph and select determining permit IDs from one decision per action and target. Storage 4 persists individual allocations on roster edges and authorizes them through the faculty endpoint. Course, section, teaching assignment, faculty, program, curriculum, facility, participation, meeting and placement ancestry are projected into Cedar. Removal and allocation edits on existing teaching assignments address the assignment entity. Adding an instructor checks the section, and setting an allocation on a new assignment checks the faculty endpoint. Stable Meeting and MeetingJoin entities feed a single placement per activity. Verified snapshots expose a prepared join keyed by its stable ID for client traversal. Committed placement and member options refer to the same join, whose manager controls ordinary physical scheduling. Client and native integration tests cover handoff, including manager-only scheduling and administrator reassignment.

See the [client upgrade guide](../doc/cedar-client-upgrade.md). For the storage 3 inventory, run the following command against a private backup. Keep the output private.

    sqlite3 -readonly -bail -header COPY.db < deploy/authority-inventory.sql


Shared interfaces
-----------------

Proposed Rust boundaries in the authorization module, available under the authorization feature on native and WASM builds. Keep protocol conversion at the edges.

    PreparedAuthority::build(input: &VerifiedTerm) -> Result<Self, PreparationError>
    PreparedAuthority::updated(&self, change: &VerifiedDelta) -> Result<Self, PreparationError>
    required_operations(base: &VerifiedTerm, candidate: &Candidate) -> Result<Vec<Operation>, ChangeError>
    PreparedAuthority::decide(&self, request: &Operation, session: &ActingSession) -> DecisionReport
    preview_configuration(base: &VerifiedTerm, edit: &ConfigurationEdit) -> Result<PolicyEffects, ChangeError>

A verified term supplies decoded committed records, security facts and root. A delta identifies its base and includes all changed and deleted keys. PreparedAuthority owns the root, immutable Cedar Entities, PolicySet and policy provenance index. Share the schema across terms. Operation is a typed enum with endpoint keys and action-specific arguments. ActingSession identifies the authenticated user, verified acting mode and any live session limits. DecisionReport records decision, determining IDs and diagnostics. PolicyEffects includes exact additions, removals, affected recipients, authority retained through other sources and review identity.

Keep the source of truth relational. Synchronize the following configuration with natural-key references and stable policy IDs. Keep credentials, session tokens and local cache pointers private.

| Data                   | Keys and required facts                                                      |
|------------------------|------------------------------------------------------------------------------|
| Catalog version        | Schema, built-ins, action groups and template revision                       |
| Group and membership   | Group ID, account, provenance                                                |
| Bundle and item        | Definition ID, revision, responsibility key and parameter mapping            |
| Assignment             | ID, revision, recipient, typed scope, issuer, optional appointment source    |
| Effective binding      | Policy ID, source ID, template revision, typed principal, target, parameters |
| Reviewed custom policy | ID, validated source, referenced keys, revision, author                      |
| Audit event            | Sequence, actor, source, operation, affected IDs, timestamp and reason       |

Use typed foreign keys, uniqueness and lifecycle constraints. Preserve existing natural-key cascades. Group a bundle revision and all binding changes into one reviewed configuration transaction. Keep the effective expansion reproducible from verified inputs. Reject stale, dangling or inconsistent expansions. For custom policies require reference-safe rewriting or reject a rename or deletion until the policy is revised. Never silently reattach old authority through key reuse.


Implementation order
--------------------

1.  **Cedar contract.** Start with [the executable examples](../tests/cedar_design.rs). Extract the shared schema and policy catalog into versioned sources under src/authorization. Replace fixture facts with projection from decoded records. Cover teaching additions, removals, workload and shared scheduling first. Extend the matrix to every current action, resource kind and creation path before cutover. Each leaf needs schema applicability, a transaction mapping, ordinary and administrative policy examples, and positive and negative tests.
2.  **Snapshot preparation.** Replace per-request entity assembly in src/authorization.rs and per-grant evaluator construction in src/authorization/grants.rs. Build on load, verified publication and replay. Reuse one prepared root across src/transactions.rs, src/server/solver_runs.rs and client/wasm/src/lib.rs. Eliminate request-time graph decoding in the authorization path. Scope caches to a verified term and root. Measure initial load, update cost and memory on the Fall 2027 fixture. Compare incremental results to clean projection after each class of change.
3.  **Domain records.** Change proto/sync.proto, canonical record keys, storage, references and typed client edits together. Replace section department and roster duplication with derived views. Add TeachingAssignment, named program anti-conflicts, section-owned meetings, joins and manager references. Update preparation, diagnostics, workload reports, placement projection, anti-conflict evaluation, query inverses, solver mapping, exports and reviewed effects. Keep one score contribution per named rule and one placement per standalone meeting or join. Preserve term-specific evidence.
4.  **Policy administration.** Replace the grant-chain storage and server administration paths with reviewed assignments, typed bindings, direct restrictions and bounded appointments. Provision self-service and college authority explicitly. Preserve last-administrator and dependent-session protections. Use concrete appointment actions for each approved operation. Separate ordinary configuration from expert policy installation. Test closure, handoff and revocation before permitting delegated writes.
5.  **Transaction integration.** Replace per-grant selection in write authority with typed operation extraction and shared decisions. Cover credentials, solver start and result acceptance, manual placements and administrative transactions. Exercise identical preview and commit decisions for a fixed root. Compare legacy and candidate decisions on private copies, listing intentional differences separately. Do not combine old and new allows.
6.  **Client and release.** Update typed public APIs, UI displays, agent workflows, changelog, guide, skills, release number and migration instructions together. Require clients to refresh verified state and rebase drafts across changed keys. Translate old references only during migration. Follow the [release procedure](../doc/deployment.md#release-and-migration-procedure). No compatibility shim, seed reload or live trial writes.


Migration gates
---------------

Run a read-only inventory on a private backup before writing ordered migrations. Record every old to new identity mapping. Use a transactional high-water mark for meeting IDs, persist mapping through conversion and verify all dependent references. Rehearse upgrade, failure rollback, restart and verified client synchronization on disposable copies.

*   Compare each section's department with its course. Stop on discrepancies. Never discard an independent owner without review. Convert each instructor into one teaching edge, comparing effective workload including unknowns, explicit zeros, unscheduled sections and alias contributions.
*   Map each existing participation to a section-owned meeting. Expand registration aliases to corresponding meetings. Map each formerly shared physical pattern to one exact join, preserving its placement once. Use its old managing department where it is a participant. Map every selector, placement, attendance override, pair exception, preference, policy and saved reference by its original type. Preserve surviving placements and review stale or ambiguous references. Convert aliases to [ordinary cross-listed sections](meetings.md#cross-listings-target) without duplicating reservations or workload. Give each former alias an explicit zero section workload and retain the former primary’s original credit allocation. Review any alias whose policies or effects cannot be preserved.
*   Existing anti-conflicts do not identify a program. Require an explicit reviewed mapping to program and local name. Use the [approved Fall 2027 mapping](../data/fall2027-review.md#cedar-migration-inventory) for the inventoried rule. Never infer program authority from course ownership. Compare target expansion, priority and score per rule.
*   Inventory existing administrator identities, active limits, direct permissions, forbids, appointment chains and issuer dependencies. Map every grant to its intended actions and paths. An old section roster permission must not accidentally authorize removal through the faculty path. Preserve restrictions on newly split actions. Require explicit disposition of recursive delegations, ambiguous roots, obsolete identities and changed privilege sets. Never silently widen access or reset credentials.
*   Reconcile changed wire keys, entropy projections, operation receipts, historical submissions and solver references. Verify counts, referential integrity, prepared activity equivalence, score vectors and access differences. Block release on unresolved mappings, unexplained privilege changes or stale verified roots.


Acceptance scenarios
--------------------

The direct Cedar tests prove the language mechanisms. They do not exercise Marmot's storage, effect extraction or complete policies. Derive integration tests independently from the target.

*   Joe adds and removes Kevin on CS 2100. Vinodh removes Kevin and sets his allocation. Vinodh cannot add him and Joe cannot set his allocation. A combined add and unauthorized override fails atomically. Neither acquires other departmental rights.
*   A three-credit section split between two people with one override of two yields two and one and a half. Verify zero, unknown, removal, retained overrides, lint evidence and no scoring change.
*   Both departments contain the join through distinct meetings. Only its manager has ordinary physical scheduling authority. Handoff to the other participant transfers authority over both members’ options, solver mobility and placement together. Reject unrelated destinations, implicit reassignment, stale requests and participation edits masquerading as schedule edits.
*   Reject an invalid policy, a malformed entity, an incorrect action/resource pair and an evaluation error even alongside a valid permit. A forbid beats independent permits. A policy cannot authorize its own installation. A faculty transfer invalidates the old personnel path. A rename preserves identity bindings and a delete followed by key reuse does not.
*   A delegated appointment disappears when its issuing authority disappears. Preview distinguishes actual loss from an independent surviving permit. A closure temporarily suspends operations. A restricted session never regains access through a new unrelated grant. Administrator exceptions require explicit acting mode.
*   Native and WASM agree on decisions and determining IDs after initial load, incremental changes, rollback and restart. Queries perform no entity or policy construction. A stale preview never authorizes a write against a newer base.
