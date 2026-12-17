Scheduling client
=================

Start at the [live guide](https://marmot.russross.com/llm/index.md) for the current skills, release and examples. The public entry point is [index.ts](../client/index.ts). Use the same module for browser and local adapters. The session holds the verified term and a single local draft. Each query describes its own scope. The caller owns display text, presentation, selection and confirmation.


Session
-------

Call `await connect(endpoint, options)`. Anonymous sessions can read. Options include an abort signal, credentials with account and password, and an optional storage object in `remember`. Set `credentials.actingRole` to `"college-admin"` only when exercising that role. Supply the same storage without credentials to restore a remembered login. Keep tokens private. Read `account`, `actingRole` and `connection`. Use `subscribe(fn)` for later connection, update, draft and stale events. The return value unsubscribes. During reconnect the last verified snapshot remains available.

Use `close()` to release resources while retaining remembered login or `await logout()` to revoke this session. An authenticated `setPassword(account, password)` is immediate. Only an acting administrator may manage another account or clear a verifier with null. Keep credentials out of draft logs and queries.

`session.describe()` returns field types by kind, named edges and their targets, editable input kinds and Cedar action names. The exported `release` identifies the software. A root identifies published data.


Read and observe
----------------

`session.live` evaluates published facts. `session.draft` evaluates the local prospective graph. Each supports query, watch, explain, lints and workloads. Use singular kind names. The following expression selects all listings used by the programs that use the instructor's actual listings.

    const taught = from("faculty", name).via("teaches")
    const related = taught.via("programs").via("sections")
    const local = related.intersect(from("section").eq("department", "Computing"))
    const roster = local.select("code", "unscheduled").include("instructors", "name")
    const {root, revision, rows} = session.live.query(roster)
    const stop = session.live.watch(roster, event => {
        if (event.status === "ready") render(event.snapshot.rows)
        else report(event.reason)
    })

Call `stop()` when done. Each row contains `ref`, `fields` and an array of related rows for each included relation. Even a unique relation uses an array. Use `at(ref)` to select a returned reference. Compound group refs include department, program and key. Keep ordered list values intact. Use the numbered physical key for an assignment. A membership with the same text has a distinct kind.

Use `via(edge)` to change the result kind and deduplicate. Use `eq(field,value)`, `prefix(field,string)`, `union`, `intersect` and `difference` before projection. Set operands must have the same kind. Finish with `select()` for references, `select(...fields)` or `selectAll()`. Include one hop per named property. For deeper paths use another traversal. A query is serializable. Equivalent direct JSON for a program roster follows.

    {"from":{"kind":"program","key":"Example"},
     "steps":[{"via":"sections"},{"where":{"field":"department","eq":"Computing"}}],
     "select":["code"],"include":{"instructors":["name"]}}

A prefix step is `{"prefix":{"field":"code","value":"SD "}}`. A set step has `op` and `other` containing another selection. Omitting select returns all fields. Use `view.explain(fromRef, edge, toRef)` for membership and supporting curriculum group references where available. Missing valid identities yield empty results. Unknown edges and fields throw.

Watchers synchronously deliver the initial result, then replacements when projected rows change. A changed root alone does not trigger delivery. An invalid projection yields an unavailable event. A later valid result resumes delivery. Use `view.workloads()` and `view.lints()` for whole-term derived reports. Recompute on update and relevant draft events.


Scheduling writes
-----------------

Use `session.check([{action:"SectionRoster",ref}])` for individual published permission decisions. Read the returned allowed flag. Review captures the full transaction decision. An individual permission does not establish that all indirect effects are permitted.

    const d = session.draft
    await d.stage([{action:"link",ref,via:"instructors",to:facultyRef}])
    const review = d.review()
    if (review.decision?.status === "accepted" && confirmed) {
        await d.commit(review)
    }

Stage accepts arrays of add or edit with ref and fields, rename with ref and to, delete with ref, and instructor link or unlink with section ref and faculty to. Stage is local. A patch replaces each named field including complete lists. Repeated edits fold into the same whole record with its original before-value. Use original draft keys through renames. Use `d.state` for current entries, before-values, desired values and stale status. An invalid intermediate graph can prevent draft queries while leaving entries available.

Review returns an object with changes and a decision. The decision is null for an empty draft. Handle denied, invalid, conflict, personal-score and protected-score separately. Retain the exact accepted review object for commit. Review again after editing or synchronizing. An adapter can retain the object behind a local handle. Unknown transport outcomes freeze the batch. Retry the original review to reuse its operation ID and bytes. A definite rejection preserves the draft for correction. Use `await d.refresh(ref?)` to accept new before-values while keeping the complete desired values. Use `d.discard(ref?)` to withdraw one input or the entire batch.

Use `session.policy.review(changes)` and `session.policy.commit(review)` with await for independent policy batches. Inspect `from("authorization").selectAll()` and `from("submission_history").selectAll()`. Grant scopes are term, department, exact resource and program. Exact resources and programs can be constrained to a department. Inspection queries never confer write authority.


Placement and solving
---------------------

`d.score()` returns null without a placement. Otherwise minimize the 50 levels in order, unplaced at zero, curriculum at 1–9 and preferences at 10–49. Inspect violations and referenced physical meetings. `d.destinations(key)` yields trials including displaced activities, broken matches and score deltas. Complete renames before exploring. A trial can fail review.

Use `d.reviewMove(edit)` to expand displacements or `d.reviewPlacement(edits, initialize, options)` for explicit assignment changes. Each edit supplies section (physical key), slot and optional room. Null slot unplaces. Initialize only for the first placement. Stage the exact accepted placement review with `d.stagePlacement(result)`. Use `await d.refreshPlacement()` for stale assignments. Review the whole draft before committing. Deferred score checks with `{forSolve:true}` apply only to intermediate solver preparation.

Stream `session.solver.workers(signal)` to select a worker. Await `session.solver.start({worker,source,sections,settings})` with live or draft source and engine, seconds and memoryBytes in settings. Omit sections for all authorized meetings. Explicit empty selections fail. Use `personal:true` to narrow changes. Stream `session.solver.watch(id,signal)` through terminal status. Aborting observation leaves the run active. Await `session.solver.cancel(id)` for graceful cancellation. A candidate may still arrive. Inspect partial coverage and fixed absences. Explicitly review and stage candidate edits through the placement API. Observation never writes.


Meeting constructors
--------------------


*   `addSection(code, fields, first = {})` builds a registration, its first membership and a meeting numbered 1. Unscheduled sections and aliases with `primary_section` have no independent meeting. Rename the section to rename owned meetings and their references.
*   To transfer ownership as a college administrator, rename the `meeting` record to the local key of an existing participant. The physical assignment, meeting grants and exception endpoints follow it. Membership selectors and participant placement grants stay with their listings.
*   `addMeeting(code, fields = {}, participation = {})` builds a meeting and its owning membership. Supply a stable numbered code. Keep gaps on deletion.
*   `supplementalInstruction(code, fields = {})` builds a one-hour SI meeting without inherited attendees or contribution to the registration's contact total. Student attendance, curriculum and matching still apply.
*   `shareMeeting(code, meeting, reason, faculty?)` returns one membership write for an existing physical key. Supply explicit attendance on every link when teaching rosters differ. To replace an existing membership, edit that record and remove any unused physical meeting in the same transaction.
*   `concurrentTeaching(code, other, faculty, reason)` returns one meeting edit permitting that instructor's overlap with the specified meeting and excluding the first endpoint from their preference roster.
*   `containedMeeting(short, long, room, faculty, reason)` returns one edit for the shorter meeting. Fix both to the same room and one explicit time each. The shorter days must fit the longer pattern at the same start. List the common instructors. Both meetings still reserve the room against third parties.

Named grants are `SupplementalInstruction`, `SharedMeeting`, `ConcurrentTeaching` and `ContainedMeeting`. Ordinary permissions on participants and resources still apply. Administrators can use raw patches for exceptional cases. Record a nonblank reason on exceptional records and each pair.

*   On `section_meeting`, inherit faculty with null or contribute `attending_faculty: {names: []}` for none. Contributions combine across participants. Set `within_section`, `participates_in_curriculum`, `participates_in_matching` and `counts_toward_contact` independently. Null defaults each to true.
*   On `meeting`, add `additional_faculty` and supply per-person `effects` with `faculty`, `skip_windows`, `skip_occupancy` and `skip_preferences`. Blocked slots remain forbidden. An instructor's preference roster must preclude simultaneous meetings. Set `requires_room` and `display_only` together to report a location without reserving it.
*   Each `overlaps` entry contains `faculty`, `other` and `reason`. Each `room_exceptions` entry contains `room`, `other`, `reason` and `contained`. Use physical keys and store each pair once. No exception cancels independent restrictions.

Use a numbered selector for a matching-pattern request or anti-conflict source on a split section. A bare section in room or time avoidance or an anti-conflict target selects all applicable meetings. Curriculum groups take listing codes.


Course catalog metadata
-----------------------

Course inputs expose `short_title`, `description`, `workload_credits`, `minimum_contact_hours`, `maximum_contact_hours`, `schedule_type`, `enrollment_classification`, `delivery_method`, `required_course`, `rotation_details`, and `rotation_hiatus` in addition to `title` and the existing catalog fields. Use lowercase schedule types with underscore separators, catalog classification codes and delivery methods `in_person`, `online`, `in_person_and_online` or `not_applicable`. Preserve absent values.


Composing queries
-----------------

Use `compare(field, op, value)` for numeric or string lt, le, gt and ge. Use `exists(edge, selection)` to keep sources with a matching neighbor. JSON steps are `{"where":{"field":"capacity","ge":30}}` and `{"exists":"instructors","other":{"from":{"kind":"faculty","key":"Example"},"steps":[]}}`. Finish a selection with `count()` or set count true to receive one numeric row.

    const sections = workflows.program(name).prefix("code", "SD ")
    const queries = timetable(sections)
    const data = session.live.batch(queries).rows[0]
    const stop = session.live.watchBatch(queries, receive)
    const first = session.live.page(sections.selectAll(), 25)

Use first.next as the optional third argument until null. Restart on a stale cursor. Limit pages to 1–1000 rows. Batches accept named queries and evaluate them together. Discover workflows with describe. Replace the $name placeholder with a natural key. Use department, faculty, program and teachingNeighborhood for common selections.

Compare assignment with effective_assignment for stored versus projected destinations. Query workload, lint, violation, effective_preferences and effective_anti_conflict with ordinary projections and watches. Use meeting.violations for current penalties. Follow meeting.conflicts to all prepared section_conflict records involving that physical meeting, including direct pairs and grouped conflicts. Follow section_conflict.meetings for all distinct participants, including the starting meeting. See [preparation](processed.md#preferences-and-rpc-results). Use availability.blockedSlots for exclusions and prepared_meeting.preferenceFaculty for preference participation.

For a solver pass selection instead of sections to evaluate a physical meeting query on its specified source. Empty or wrong-kind selections fail. For example use `sections.via("memberships").via("physical").select()`.


Faculty preference inputs
-------------------------

Read the authored `preferences` by faculty name. Preserve request order and the complete list on replacement. Use a `days` bit mask with MTWRFSU worth 1, 2, 4, 8, 16, 32 and 64 respectively. Times use minutes from midnight. Use null for unused scalar fields and an empty array for unused targets. Preparation supplies effective priorities and meeting keys. For example, a request to avoid room switches uses the following object.

    {"kind":5,"section":null,"slot":null,"other_faculty":null,"minutes":null,"targets":[],"effective_priority":null}

| Kind      | Meaning in order                                    | Additional input                                        |
|-----------|-----------------------------------------------------|---------------------------------------------------------|
| 1, 2      | One day off, no day off                             | None                                                    |
| 3         | Same day off                                        | other_faculty with a matching reciprocal request        |
| 4, 5, 6   | Even spread, avoid room switches, minimize rooms    | None                                                    |
| 7         | Avoid a slot                                        | slot names a concrete slot                              |
| 8, 9      | Avoid rooms, avoid times for one section            | section selector and targets naming the relevant tags   |
| 10        | Match time patterns                                 | targets naming unambiguous section or meeting selectors |
| 11, 12    | Avoid gaps shorter than, longer than a bound        | minutes                                                 |
| 13, 14    | Avoid clusters shorter than, longer than a bound    | minutes                                                 |

See [input conventions](input.md#authoring-conventions-and-preference-payloads) for limits and [scoring rules](scoring.md#rules) for exact measurements. Compare `effective_preferences` and diagnostics to explain inactive requests or a change in effective priority.


Program authority
-----------------

Use the exact program name returned by the catalog query. The optional subject is a course token. The department condition concerns the editable resource. The authenticated issuer and effective restrictions remain in force.

    const scope = {kind:"program", name, withinDepartment:"Computing", subject:"SD"} as const
    const changes = grantGroup("schedule-sd", account, "SectionScheduling", scope)
    const review = await session.policy.review(changes)

SectionScheduling covers teaching roster, delivery and room and time options. Obtain ordinary SpecifyRoom rights separately. ProgramAdvising covers ProgramRequirements and ConflictPriority. Omit subject on curriculum group grants. To authorize only soft priority changes use one change with kind issueGrant, name, grantee, action ConflictPriority and scope. CurriculumRule also governs rule lifecycle and other fields. Priority-zero protections still apply.

Each expanded grant has its own name ending in slash and action. Inspect the resulting policy before applying. Keep the policy review object locally. Submit with `await session.policy.commit(review)` only when authorized.


Read receipts
-------------

Every live or draft query and page includes a `receipt`. Pages cover the entire selection. The `receipts` map of a batch contains one receipt per name. Use `session.live.validate(receipts)` for published preconditions. Results follow input order. A changed result supplies `current` and a replacement receipt. An unavailable result includes a reason. Draft receipts only apply to draft comparisons.

Use `view.read(request)` for a uniform result and receipt. Supply `op` and the indicated fields. Query takes a serialized query, explain takes from, via and to, destinations takes a meeting key, score takes no fields and check takes principal, action and ref. An explicit principal is speculative. Use session.check for logged-in authority.

    const selected = from("section").prefix("code", "SD ").select("code")
    const {rows, receipt} = session.live.query(selected)
    const [check] = session.live.validate([receipt])


Proposals
---------

Use `session.proposals` for all steps. No proposal call commits. Keep the original proposal unchanged, including the resolved before-values, preconditions, decision and checksum.

*   `simulate({principal?,description?,preconditions?,changes?,placements?,initialize?,queries?})` evaluates an isolated batch. A principal supplies account and optional actingRole. Use the same input edits as draft.stage, explicit placement edits and named prospective queries. Check validations first, then decision, proposal, results and any projectionError. Failed preconditions stop simulation. Inspect decision even when a proposal exists.
*   `export(preconditions?,description?)` runs the same checks for an open draft and returns the same result shape. Resolve stale edits before transferring.
*   `send(account,proposal)` resolves to true if a listening stream accepted delivery. Limit the encoded payload to 512 KiB. There is no inbox.
*   Iterate `subscribe(signal)` while the signed-in user opts in. Wait for the listening event. A proposal event carries proposal. Abort to stop. Show a disconnected state if the stream ends. Treat all sender claims as unverified.
*   `inspect(proposal)` repeats preconditions and evaluates the draft under the receiving identity. Check validations, decision and effectsChanged. Catch malformed or stale changes. Show the actual changes. Dismiss misdirected requests. Automatically reject stale exploration and tell the user to ask their agent to recheck and revise.
*   `adopt(proposal)` repeats validation and stages only an accepted batch in a session with no open draft. Check staged and show any changed effects. The optional second argument `{overridePreconditions:true}` explicitly waives exploration checks alone. Omit it in the standard UI. Use ordinary draft review, editing, discard and explicit Save after adoption.


Dependent logins and releases
-----------------------------

Use `await session.dependents.issue(seconds, grants?)` on the parent login. Choose 1–1800 seconds. For local agents supply 1–256 distinct existing scheduling grant names held by the account. Inspect authorization.grants by grantee, action and scope. Omission inherits the parent acting context. An empty array is invalid. Restricted sessions operate through those grants with no administrator role, policy administration or solver access. Children cannot issue sessions or change passwords. Treat the returned string as a secret. Pass it to `connect(endpoint,{credentials:{dependent:token}})` without remember. Use `await session.dependents.list()` to inspect this login's children and `await session.dependents.revoke(id)` to revoke one. Logout ends the corresponding login and its dependents.

The server checks the client release on each gRPC-Web request. A mismatch rejects the request with gRPC code 9 and a message starting with `Upgrade required`. Check both because other failed preconditions also use code 9. Initial `connect()` can reject before returning a session. On a mismatch in the update stream the session publishes the `upgrade-required` connection phase and stops reconnecting. Follow the [browser reload workflow](workflows.md#browser-upgrades) or fetch fresh matching JS and WASM for Bun. Resolve uncertain writes before closing a session.
