Marmot client and relationship model
====================================

December 16, 2026 design record. See [the binding API](../spec/api.md) for implemented behavior and [roadmap](../TODO.md) for pending work. Examples below describe the design target.

Give the UI adapter, MCP server and local terminal adapter the same typed model. A caller can discover a relationship, select its endpoints, inspect its origin, watch changes and propose a mutation using the same identities throughout. Adapters own labels, layout, navigation, confirmation prompts and conversation state. The library owns semantics, synchronization, drafts and review.


The small interface
-------------------

Keep `connect` and session lifetime, authentication, remembered login and connection state. Replace the current collection of report methods with two instances of the same interface, `session.live` and `session.draft`. The latter also supports writes. One session has one local scheduling draft. A session has no selected scope.

    View.query<K extends Kind, R>(query: Query<K, R>): Snapshot<R>
    View.watch<K extends Kind, R>(query: Query<K, R>, receive: (event: Update<R>) => void): Unsubscribe
    View.explain(request: ExplanationRequest): Explanation
    Session.describe(filter?: CatalogFilter): Catalog
    Session.check(requests: readonly ActionRequest[]): readonly Decision[]

    Draft.stage(changes: readonly Change[]): DraftState
    Draft.review(options?: ReviewOptions): Review
    Draft.refresh(refs?: readonly Ref[]): Promise<RefreshResult>
    Draft.discard(refs?: readonly Ref[]): DraftState
    Draft.commit(review: AcceptedReview): Promise<Receipt>

These signatures show the operations. The [type example](query-example.ts) specializes query results and demonstrates inference for successful snapshots. Keep session events for connection, verified root, identity and draft state including stale entries. Use query watches for data. Expose the current state when subscribing so no initial event can be missed.

Keep operations with distinct lifetimes separate.

*   `session.policy.review(changes)` and `session.policy.commit(review)` use the existing server-reviewed policy transaction. Expose published grants, restrictions, controls and submission history as queryable records.
*   `session.solver.workers(signal)`, `start(request)`, `watch(id, signal)` and `cancel(id)` preserve streaming, resource limits and cancellation. A candidate is a proposed scheduling batch with coverage, score, source revision and solver metadata. Observation alone never stages it.
*   `session.setPassword`, `logout` and `close` retain their existing boundaries. Credentials never enter queries, reviews or graph events.

Export typed constructors and pure functions alongside the session. A meeting preset expands to ordinary changes. A department overview expands to ordinary queries. Neither requires a session method.


Facts and identity
------------------

Use one catalog with stable singular kind names matching the input and published records. Preserve field names and units. A reference is a discriminated value. Keep existing input references, including `{kind:"student_group", department, program, key}`. A program uses its existing name key. Its owning department is a separate fact. Use typed components for composite keys, including pairs. Never require clients to parse internal record paths, concatenate NULs or retain snapshot-local indices.

Distinguish four kinds of information in discovery.

| Origin         | Examples                                                            | How to change it                                        |
|----------------|---------------------------------------------------------------------|---------------------------------------------------------|
| Authored       | Section, section membership, meeting, assignment, student group     | Stage changes to the owning records                     |
| Prepared       | Effective meeting domain, conflict pair, active preference          | Follow evidence back to authored inputs                 |
| Evaluated      | Projected assignment, violation, workload, lint, destination trial  | Change inputs or placements and evaluate again          |
| Control        | Grant, restriction, closure, submission event                       | Policy transaction, with history read-only              |

Expose raw assignment and projected assignment separately. A rejected historical assignment is still addressable for repair. Represent no placement, an unplaced activity, a roomless placement and an empty permitted domain distinctly. Preserve unknown values as null, empty collections as empty arrays and omitted projection fields as absent. A derived row without durable identity has a documented result-local key and cannot be used as a write target.

An edge has a source, relation name and target. Address a teaching assignment as `{from: sectionRef, via:"instructors", to: facultyRef}`. When a connection carries additional state or can occur more than once, expose its existing record or occurrence. In particular, traverse section → membership → physical meeting. Preserve the local membership number even for a shared physical owner. Use the owning list and authored position for ordered occurrences, valid only against the captured list value.

`describe()` returns release, schema version and a compact index of kinds, actions, predicates, operations and named recipes. `describe({kind:"section"})` returns key schema, scalar types, units, nullable fields, enum values, defaults, editable fields and facets, links, inverses, cardinalities, dependencies, supported grant tests and example expressions. Return machine-readable constraints and rule identifiers alongside concise explanations. Expose which checks require a full prospective transaction. Use the same catalog for validating JSON, generating TypeScript declarations and documenting the adapters.


Relationship catalog
--------------------

Give each relation one definition in the proposed `spec/relationships.md`. Record its endpoints, inverse, multiplicity, source facts, derivation, evidence, mutation resource and Cedar mapping. Use separate names for distinct questions even when the answer often coincides.

| Forward traversal                     | Reverse traversal                    | Definition or source                                                          |
|---------------------------------------|--------------------------------------|-------------------------------------------------------------------------------|
| section.offering                      | course.sections                      | Original registration course                                                  |
| section.owner                         | department.sections                  | Explicit listing department, independently of instructor and course           |
| faculty.home                          | department.faculty                   | Authored affiliation                                                          |
| section.instructors                   | faculty.teaches                      | Assigned roster, including unscheduled sections                               |
| section.memberships                   | section_meeting.listing              | Local numbered participation records                                          |
| section_meeting.physical              | meeting.memberships                  | Direct reference to the physical owner                                        |
| meeting.owner                         | section.ownedMeetings                | Unique owning listing                                                         |
| meeting.prepared                      | prepared_meeting.source              | Same physical key, effective facts from preparation                           |
| prepared_meeting.attendees            | faculty.attends                      | Union after contributions and additions                                       |
| prepared_meeting.eligibleRooms        | room.eligibleMeetings                | Prepared room choices, independent of occupancy and actor                     |
| room.allocatedTo                      | department.allocatedRooms            | Explicit allocation, empty authored list expands to all departments           |
| program.sections                      | section.programs                     | Original listings selected by curriculum rules as defined below               |
| program.courses                       | course.programs                      | Named courses plus courses of explicitly selected sections                    |
| conflict_group.includes               | conflict_group.includedBy            | Direct same-program links, with a separate named transitive expansion         |

Define `program.sections` for structural use from authored student requirements and conflict selectors, including disabled groups and reductions, matching the current inspection behavior. Follow group inclusions with a visited set. An explicit section contributes its course for discovery but does not pull in sibling sections. A course selector selects all its listings. Keep aliases distinct. Provide separate evidence for active scoring contributions under [processed data](../spec/processed.md). No authority follows from sharing a room, instructor, course, prerequisite or physical meeting alone.

For example, `faculty.teaches → section.programs` finds programs using the actual listings taught. `faculty.teaches → section.offering → course.programs` also finds programs selecting another listing of the same course. Callers choose the path. Do not define an unrestricted "related to" closure.

Use existing [meeting semantics](../spec/meetings.md) for teaching, workload, attendance, occupancy and preference participation. Expose each independently. Reuse the preparation results for resolved facts. Preserve enough provenance to explain expansions on demand, including direct versus tag choices, originating selectors and exclusions. A relationship explanation returns the rule ID, endpoint references and supporting paths. A failed membership test identifies the unsatisfied condition when available. A score explanation identifies contributing criteria, priorities and subjects. Never infer a machine-readable cause from a rendered message.


Query algebra
-------------

A selection yields a set of references of one kind. A projection turns a selection into rows. A query is data. The TypeScript builder produces the same serializable expression an agent can submit directly. No callbacks, source evaluation, arbitrary recursion or separate text parser.

    const taught = from("faculty", "Jeff").via("teaches")
    const programs = taught.via("programs")
    const related = programs.via("sections")
    const local = related.intersect(from("department", "Computing").via("sections"))
    const roster = local.select("code", "unscheduled").include("instructors", "name")
    const result = session.live.query(roster)
    const stop = session.live.watch(roster, receive)

Proposed JSON for a smaller instance of that same language:

    {
        "from": {"kind":"program","key":"Software Development MS"},
        "steps": [
            {"via":"sections"},
            {"where":{"field":"department","eq":"Computing"}}
        ],
        "select":["code","unscheduled"],
        "include":{"instructors":["name"]}
    }

*   Start from a kind, exact reference or typed reference set. A missing valid key yields no rows. Reject malformed keys. Traverse a named edge in either direction via its catalog name. Deduplicate references at each step.
*   Restrict with typed equality, ordered comparisons, literal string prefix or containment, null tests, edge membership and existential tests on related selections. Combine with all, any and negation. Use explicit null tests for missing values. Use union, intersection and difference on selections of the same kind. Only named derivations perform recursive traversal.
*   Always return the reference. `select()` returns references only. `selectAll()` includes all fields of the root kind. `include` projects one named relation per property with its declared multiplicity, preserving parent rows. For deeper data use another traversal in the same named query batch. Reject duplicate projection names. Support a terminal count over distinct results.
*   Default to natural key component order with deterministic byte ordering. Explicit order uses scalar fields and the natural key as final tie breaker. Page after filtering and ordering. Bind the cursor to the expression, root and local revision. A stale cursor returns a structured error, never a mixed page. Watches use complete results or an explicitly ordered top N.
*   `batch({sections: roster, meetings: ..., rooms: ...})` is also a query. Evaluate every part on one immutable view. Resolve cross-references by key. This lets a UI hydrate several collections without repeated nested records or inconsistent roots.
*   Parameterized evaluations such as `destinations(meetingRef)` produce typed read-only rows. Keep displacement, broken matches and score deltas. A trial is neither authorization nor a staged move. Expose score levels and individual violations independently. Preserve multiplicity of penalties.

Validate before executing. For instance, `meeting.eligibleRooms` returns an unknown-edge error with the failing step, actual kind and valid alternatives. The valid path is `meeting.prepared → prepared_meeting.eligibleRooms`. A typed builder rejects the same error at compile time. Distinguish invalid requests, unavailable derived state, denied actions, stale revisions, transaction conflicts and unknown commit outcomes with discriminated errors and affected refs.


Watching a changing term
------------------------

A snapshot contains the verified root, local draft revision or null, and the result. A draft revision increases on local changes. The pair identifies the evaluation base. Never mix a newer actor or policy with an older root.

Deliver an initial snapshot synchronously. After a complete verified update or local draft transition, reevaluate affected watches together. Deliver one replacement per changed result, including ordering, projected fields and membership. Ignore changes to unselected fields unless they influence selection, order or derivation. A changed root alone emits a session event. A rename removes the old key and adds the new one. A watch on the old key becomes empty.

For the first implementation, reevaluate all registered queries once per transition, share identical results and compare projected values excluding revision metadata. Do not diff serialized inspection prose. Keep the last verified view while reconnecting. Invalid draft projections deliver a typed unavailable event and recover on the next valid projection. Never silently substitute published data. Unsubscribe is idempotent. Isolate subscriber failures.

A long-lived adapter can hold subscriptions under local handles. A pull-oriented agent can request the latest result since its last delivery, receiving an unchanged marker or a complete replacement. Coalesce intermediate results for slow readers. This is current-state observation. Historical audit requires explicit history records. Keep handles, paging budgets and transport notifications in the adapter.


Changes, effects and review
---------------------------

Use discriminated changes with typed references. Accept create, patch, rename, delete, link, unlink, initialize placement, place and unplace. Restrict link operations to catalog relations with an unambiguous writable direction. Inverse navigation does not create another write path. Edit a membership record for a relationship with its own attributes. Replace ordered lists as units. Keep named multi-record constructors for [meeting exceptions](../spec/authorization.md#meeting-exceptions).

    const listing = {kind:"section", key:"SD 6100-01"} as const
    const instructor = {kind:"faculty", key:"Math colleague"} as const
    const draft = session.draft
    draft.stage([{op:"link", from:listing, via:"instructors", to:instructor}])
    const proposed = draft.query(from("section", listing.key).select("code").include("instructors", "name"))
    const review = draft.review()
    if (review.status === "accepted") await draft.commit(review)

Names are illustrative. Staging is always local. Capture the first whole before-value and fold changes in order against the staged value. Linking an existing member or removing an absent member is a no-op. Normalize roster operations to the existing section record. Retain the original identity for draft entry operations across renames and expose the destination identity for queries against the resulting graph. Return the rename map.

Validate change shapes atomically at stage time. Allow incomplete prospective graphs during authoring. Expose draft entries, current values and validation failures even when preparation fails. Review the entire candidate using the existing [transaction contract](../spec/transactions.md). Return separately:

*   Explicit and cascaded writes with before and after values, including displacement.
*   Required action and resource pairs with decisions, grant chains, restrictions, closures and unmet conditions.
*   Derived effects, including workload changes, domain changes, newly invalid assignments and affected criteria. Distinguish known changes from dependencies that were merely reevaluated.
*   Validation errors, diagnostics, score comparison, protected priorities and personal placement restrictions.

Allow `draft.review({also: changes})` to preview a hypothetical batch without modifying the draft. Return the exact expanded changes for explicit staging against the same base. Only an ordinary accepted review of staged changes can commit. Keep deferred score reviews for solver admission separate. Bind review handles to the session, draft revision, reviewed values and guarantees. Reject altered batches. Preserve server revalidation and allow unrelated concurrent writes. Never turn a snapshot root into a global commit precondition.

Expose stale entries with original, desired and current values. Refresh explicitly accepts the new before-value while retaining the entire desired value. Discard withdraws selected entries or the batch. Freeze an unknown outcome and retry the same commit with the original operation ID and bytes. An adapter holding a review for an agent uses a session-local handle. It cannot reconstruct an accepted review from arbitrary JSON.

Resolve bulk selections once to concrete refs for staging. Never rerun a selection at commit to discover extra writes. A named move helper can expand a trial to explicit displacements. A solver request can take a typed physical meeting selection, resolved against its declared source. Reject a selection resolving to zero meetings before encoding the current RPC, where an empty list means all authorized meetings. Request all authorized meetings explicitly.


Authority and scopes
--------------------

A scope is a selection before projection. A grant is a named principal, action set and predicate on the resource of each action, with existing issuer, parent and delegation facts. Keep readable scopes independent of write authority. Looking through another department's data never changes the principal.

Give every entity and edge kind a read target and a defined read action in the catalog. Today's universal read rule can be evaluated once for the session. For completeness tests enumerate every returned entity and traversed edge and construct a valid Cedar read request for it. Aggregate and derived queries must identify their contributing readable inputs. Revisit filtering and inference before adopting any restricted reads.

Use a shared Rust resource projection for check, review, commit and solver admission. For each concrete request expose the applicable owner department, managing listing, teaching roster, program set and subject as typed Cedar facts. For group edits expose the owning program. Use hierarchy membership only for actual containment. Preserve distinct named sets for allocation and curriculum interest. Compute facts from the same relations used by queries. Keep the current Rust provenance walk and prior committed policy. Batch checks reuse decoded records and the validated grant book for a root. Avoid rebuilding them per row as the current WASM single-action path does.

Start with a deliberately small persistent subset. Accept a term, exact target or conjunction of compatible tests on owner department, named program and subject. Use the same typed predicate nodes as queries. Bind natural identities through foreign keys. Translate conjunctions to Cedar conditions on projected attributes. Reject unsupported predicates with the failing expression and reason. Never silently freeze a dynamic grant into a list. For exceptions an administrator can explicitly issue a reviewed list of exact grants.

For delegation, a child retains all parent tests and can add tests. An exact target can narrow a parent if the parent still applies at issuance and use. Retain existing scope and action checks for every link. Expand named action groups at issuance and record the expansion so later changes to a preset do not silently broaden an existing grant.

### Two acceptance cases

*   **Jeff** gets `SectionScheduling` on Computing-owned listings selected by the Software Development master's program, optionally restricted to subject SD. Expand to roster, delivery, time and room option actions. Derive subject by the exact leading subject token of the listing's course code, with an absent token failing the predicate. Validate this convention against the term before adopting it. No registration transfer, curriculum editing, unrelated faculty editing or placement follows. Apply options to the physical owner and participation to its listing. Preserve independent checks on shared effects and named exceptions. Include the separate ordinary `SpecifyRoom` permission in the workflow if missing, with allocation and override still enforced.
*   **Nikki** can receive program requirements editing, soft priority editing or both for one program. Split current `CurriculumRule` checks by semantic difference. Requirements cover authored student choices and curriculum membership. Priority covers soft priority values. Keep profile, rule lifecycle, participation switches, reduction semantics and unrelated anti-conflicts explicit. Preserve the existing broad action for previously authorized edits and its restrictions. No narrow permit bypasses a broad prohibition. Keep hard rules and their transitive protection college-only.

For existing resources require authority for removal in the old graph and introduction in the proposed graph. Require both sides for changes of scope. Authorize edits to a relationship that creates scope independently. Review any newly covered resources. A valid roster change can expand effective teaching relationships without unlocking profile, employment or preferences. A valid program membership change can alter Jeff's future scope. Reevaluate dynamic scopes on the next root. Treat disabled-group inclusion in scheduling grants as a deliberate choice to review separately from its usefulness in discovery.


Implementation sequence
-----------------------

1.  **Catalog and a vertical slice.** On acceptance put relationship definitions in `spec/relationships.md`, expression and subscription semantics in `spec/queries.md`, recipes in `spec/workflows.md` and link them from AGENTS.md. Update authorization, transactions and API targets where behavior changes. Start with faculty → listings → programs → listings → memberships → physical meetings → prepared domains. Implement `Relations::build`, typed adjacency lookups and evidence in `src/relationships.rs`. Reuse selector expansion from `src/transactions.rs` and membership resolution from preparation. Extract shared functions first. No storage change for reads.
2.  **Typed local queries.** In `src/queries.rs` validate a serializable expression against the Rust catalog, resolve names to typed identifiers and execute over one snapshot. Intern natural keys per snapshot. Use sorted compact adjacency lists and reverse indexes for frequent traversals. Build evidence only on request. Keep solver indices private. Generate field and link maps for `client/query.ts` with the native build and check for drift against the wire projections. Add cache entry points to `client/wasm/src/lib.rs`. No query RPC or new database service.
3.  **Live and draft views.** Swap the index only after synchronization and identity resolution. Cache draft projections by root and revision. Start with whole-index rebuilds. Measure build cost, memory and watch latency on isolated Fall 2027 data before adding incremental maintenance. Port report dependencies from `client/lints.ts` and `client/inspection.ts`. Keep domain-specific calculations with their existing evaluators. Replace string labels and inspection ownership maps as traversal inputs.
4.  **Editing and adapters.** Normalize staged changes in `client/draft.ts`, expand review results in Rust and preserve transport receipts. Move meeting and move constructors into pure helpers. Migrate the terminal, `data/seed-server.ts` and client tests. Provide JSON catalog, query, watch, changes and review handles for local and MCP adapters. Keep transport-specific protocol work separate.
5.  **Dynamic grants.** Extend `proto/sync.proto`, `src/store/policies.rs`, policy publication, request projection, grant containment, macro expansion and client policy types together. Version the Cedar schema. Migrate existing scopes and action semantics in place and test on a private backup. Check broad and narrow forbids, delegation, closures, rename and delete behavior. This is the highest-risk step and can ship independently after the read and editing changes.

### Replacement map

| Current API family                                        | Replacement                                                           |
|-----------------------------------------------------------|-----------------------------------------------------------------------|
| scopes, selectScope, scopeLabel, inspect, related items   | Explicit selections, projections and adapter-owned labels             |
| inputs, readInput, calendar, summary, policy, history     | Live or draft queries by kind and ref, counts and batches             |
| timetable, workloads, lints, draftReports                 | Named query batches over authored, prepared and evaluated data        |
| watchInputs, watchInspection, watchTimetable, watchLints  | View.watch on the same expressions                                    |
| allowsAction with encoded keys                            | Session.check with typed actions and refs                             |
| begin, editInput, editInputs, preview, rollback           | Implicit local draft, stage, observable state and discard             |
| score, destinations, reviewMove, reviewPlacement          | Evaluated queries, change constructors and hypothetical review        |
| stagePlacement, refreshPlacement, refresh, commit         | Stage, refresh and explicit reviewed commit for all scheduling edits  |
| Solver, policy, password and lifecycle operations         | Dedicated services and session methods described above                |

Cut over the public client in one documented breaking release. No compatibility layer. Update `client/release.json`, `deploy/changes.md`, guide, skill, terminal documentation and API reference with old-to-new calls and changed defaults. Publish through the existing release procedure only after the replacement is ready. Coordinate the independently versioned policy migration if it ships later.


Acceptance checks
-----------------

*   Build fixtures from the specifications with a course selector, a single sibling listing, nested groups, a disabled group, aliases, one unscheduled listing and a shared numbered meeting. Assert exact query results, origin paths and inverses. Compare native, WASM and JSON results. Compile the type examples with positive and negative cases.
*   Run two isolated clients. Change curriculum membership without editing the returned listing. Expect one watch update. Change an unselected phone number and expect none. Exercise a stale page, a rename, an invalid draft followed by repair, reconnect and unsubscribe.
*   Have Jeff add and remove a Math instructor. Verify workload changes, no authority over that instructor's preferences, correct subject filtering and rejection of curriculum edits. Test Nikki's grants separately and together. Confirm a change to a hard group's descendant fails.
*   Exercise an expired review, concurrent roster replacement, an unrelated edit, a lost reply, explicit displacement, a solver candidate after a draft change and an empty solver selection. Verify no hidden writes or broadened solve.
*   Follow project formatting, Clippy and affected Rust checks, then `make -C client check`. Verify deployed declaration generation and the isolated importer. Never run the importer against the shared database.
