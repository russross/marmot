Client session API
==================

The browser UI and terminal use the same public session. The library owns the model and controller, including synchronized state, relationships, optimistic writes, and observable results. Exact exported signatures live in [index.ts](../client/index.ts).

API reference
-------------

Import the public API from `client/index.ts`, or import `connect` from the deployed browser module. The exported TypeScript types are the source for exact signatures.

| API                                | Behavior                                                                                                                                             |
| ---------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `connect(endpoint, { signal?, credentials?, remember? })`   | Loads WASM, bulk-loads and verifies one snapshot, and starts following updates. Rejects on initial load failure. The optional signal closes the session. Credentials supply the account, password, and optional college-admin acting role. |
| `session.account`                  | Account verified against the current root, or null while unavailable, anonymous or closed. |
| `session.actingRole`               | Selected `"college-admin"` role or undefined. Authorization also requires the corresponding live grant. |
| `session.summary()`                | Returns term identity, root, total counts, and placement state. `term` and `unplaced` can be null. This summary covers the full term.                  |
| `session.connection`               | Reports `ready`, `reconnecting` with a message, or `closed`. Reads during reconnection and after close use the last verified snapshot.                 |
| `session.scopes()`                 | Lists valid scope descriptors for the current term. Faculty accounts start in personal scope. College-admin and other sessions start in college scope.                                                              |
| `session.scope`                    | Returns the currently selected scope.                                                                                                                 |
| `session.selectScope(scope)`       | Selects an exact descriptor from `scopes()`. An unavailable scope throws. If a selected scope is later removed, scoped queries return no rows until a new scope is selected. |
| `session.inspect({ kind, terms? })` | Returns a synchronous scoped inspection of the current snapshot. An empty term list matches all rows of that kind.                                    |
| `session.watchInspection(query, listener)` | Calls the listener immediately and when the visible result changes after synchronization or a scope switch. Returns an unsubscribe function.     |
| `session.subscribe(listener)`      | Observes later `connection`, `scope`, `update`, `draft`, and `stale` events. Read getters or call `summary()` for initial values. Returns an unsubscribe function.      |
| `await session.logout()`           | Clears the matching saved sign-in, revokes this login on the server and closes. Other independent logins remain valid. |
| `session.close()`                  | Aborts the watcher and pending network work, sends a closed event, releases WASM cache memory, and ends subscriptions. Repeated calls are safe.        |

Sign-in lasts 90 days from login. Pass `remember: localStorage` with credentials to persist the opaque bearer token and selected role for the normalized server endpoint. The client accepts a storage object with `getItem`, `setItem` and `removeItem`. Use HTTPS or a loopback endpoint. The password stays out of storage. Any script on the UI origin can read local storage, so use a trusted, dedicated origin. Omit `remember` for an in-memory session.

On startup pass the same storage without credentials. The server checks the remembered session through WhoAmI. Missing, malformed, expired or revoked logins leave the client anonymous. A rejected token is removed. Connection failures retain the saved login. Omit both options to browse anonymously even with a saved login.

Use `close()` or abort for normal page teardown. Both preserve sign-in. Call `logout()` on the open session for explicit sign-out. It closes even if revocation fails. A rejected promise means the server may still accept the token. Logging out in an older tab leaves a newer saved login intact.

`kinds` lists the supported query kinds. `scopeLabel(scope)` returns a display label. Use the complete scope descriptor as selection state because labels can coincide.

Every `Inspection` contains an opaque stable `key`, a `summary`, `details` with `label` and `values`, and `related` groups with a `label` and items. A related item contains only `key` and `summary`. Use keys for rendering identity. A natural-key rename changes the key. Treat labels and summary text as presentation. Render them as text and use the structured relationship groups for layout. Do not parse summaries to infer a section's scheduling state, permissions, or identity.

A `SessionEvent` with type `update` contains the new summary and the observed changes. Each change has an `action`, a record kind, and a diagnostic location. These events support status and troubleshooting. Views should subscribe with `watchInspection` and replace their rendered result as a unit. The data and inspection index already reflect the new published root when callbacks run.


Typed reads and reports
-----------------------

Use the exported `release` string for software compatibility. The snapshot root identifies published term data. `session.calendar()` returns the term name, dates and holidays, or null. The following methods return detached copies.

*   `session.inputs(kind)` returns scoped published `{ref,value}` rows for a singular input kind. Preserve the entire reference, especially on conflict groups. `watchInputs(kind, listener)` delivers the initial rows and replaces them when values or scope change. It returns an unsubscribe function. Faculty-owned availability and preference records follow visible faculty. Memberships and authored anti-conflicts follow their source listings.
*   `session.timetable()` and `watchTimetable(listener)` use one verified snapshot. `placement` is `"active"` or `"absent"`. Each `sections` row holds a raw `section`, catalog `title`, resolved `instructors`, inherited `details` and local `memberships`. Aliases follow the primary. Unscheduled registrations have no memberships. Each `meetings` row holds authored `meeting`, prepared `domain`, term `block` (`full`, `A`, `B`), nullable raw `stored` assignment and nullable effective `placement` with full `slot` and nullable `room` records. Render only the effective placement. Use `domain.listings` and `domain.faculty` for participants. Referenced keys can extend outside the visible rows. A shared activity appears once.
*   `session.draftReports()` projects the current open draft into scoped `timetable`, `workloads` and `lints` without submitting or replacing the published views. With no pending edits it returns the published reports. Recompute on demand after draft and synchronized updates. Invalid or stale drafts can throw. Use `reviewDraft()` for the actual decision.
*   `session.policy()` returns the current term-wide policy or null. `session.submissionHistory()` returns chronological department events with `department`, `actor`, UTC `at`, `closed` and nullable `note`. Read these on startup and synchronized updates. An explicit department closure accepts an optional note. Omit the note for whole-term changes.

Use nullable `planned` on courses and faculty, nullable `requested_sections` and a set of `faculty_pool` names on courses. A planning mismatch is advisory. The section count override has a separate curriculum scoring purpose. Store section `historical_enrollment` and `enrollment_term` together. Null means unavailable. Building `name` is the short key and `display_name` is optional. Conflict groups accept an optional `description`.


UI workflow
-----------

1.  Open one session for the term view. Display the connecting screen until `connect` resolves. Use an abort signal if navigation can cancel startup. Handle failure at this boundary.
2.  Populate the scope picker from `session.scopes()`. Pass the chosen descriptor to `selectScope`. Refresh picker choices after an update. Keep the current selection visible when it disappears so the user can choose where to go next.
3.  Start an inspection subscription for the selected screen and search terms. Render the supplied rows in the callback. When the screen or search terms change, dispose of its previous subscription and register the new query.
4.  Subscribe to connection events for the status display. Keep rendering the last result during reconnection. Leave fetches, root comparisons, cache invalidation, and data replacement to the session.
5.  Unsubscribe when each screen is removed. Close the session when leaving the term view.

    const session = await connect("https://marmot.russross.com");
    const unsubscribe = session.watchInspection(
        { kind: "courses", terms: ["cs", "2810"] },
        renderCourses,
    );

Inspection scopes
-----------------

*   **College** includes all term records represented by the inspection kinds.
*   **Department** includes its courses, sections, faculty, programs, and their owned conflict sets.
*   **Program** includes its conflict sets and the courses and sections those sets name, including referenced records in other departments. A course selector includes all its sections. A section selector includes that section and its course. Faculty teaching the resulting sections are available in this view.
*   **Faculty** includes that person, their assigned sections and the courses of those sections. Additional and shared meetings follow teaching and attendance relationships.
*   All scopes include term metadata and the shared rooms, times, tags, and buildings directly used by visible records. Related summaries use the same scope as top-level rows. Prepared pair conflicts are visible within a scope when both sections are present.

All scope descriptors are selectable, and the session holds the complete dataset. The selected view does not authorize edits.


Input editing API
-----------------

| API                            | Behavior |
| ------------------------------ | -------- |
| `session.readInput(ref)`       | Returns the typed editable value including any staged changes. Absence is `undefined`. |
| `session.editInput(write)`     | Accepts a typed `add`, `edit`, `delete`, or `rename`. Call `begin()` first for every UI edit, including autosave. Calling this outside a batch immediately attempts a commit. |
| `session.begin()`              | Opens one batch in the selected scope. Close the draft before changing scope. |
| `session.preview()`            | Returns the current draft state, captured before, proposed after, synchronized current value, and stale flags, or `null`. |
| `session.reviewDraft()`        | Evaluates the pending changes locally. An absent or empty draft returns `null`. Reports accepted, denied, protected-score, personal-score, conflict, or invalid, with the placement score delta when applicable. A denial includes the denied action and natural resource key when a specific action failed. A protected-score rejection includes the first worsening priority and its before and after counts. |
| `session.refresh(ref?)`        | Syncs, then acknowledges observed overlaps on one entry or all entries. Returns the stale entries as they appeared before refreshing. |
| `session.commit()`             | Submits the captured group as one optimistic write. A rejection leaves it pending and requires a fresh placement review before retrying. |
| `session.rollback(ref?)`       | Withdraws one entry or discards the entire draft. |

Use `inputs("student_group")` and `inspect({kind:"studentgroups"})` alongside program conflict groups. Supply an explicit priority 1–9, optional description and headcount, `enabled` (defaults to true) and ordered `requirements` such as `[{courses:["CS 4307","IT 2300"]},{courses:["CS 2810"]}]`. Each entry is one required choice. Replacing the array replaces every requirement. Enabled groups apply a standalone clique and a program-wide soft reduction of 10 per alternative set. Only acting college administrators may author hard conflict or anti-conflict rules, including changing groups included in hard rules.

Room `departments` is an unordered grant list. Empty permits all departments subject to normal edit rights. Check `AllocateRoom` for changing the list. A new option outside the physical owner's allocation requires `OverrideRoomAllocation` in addition to `SpecifyRoom`. Check both against `room/<name>`. Placement requires separate authority. Review the entire proposed edit to check tag expansion and other effects.

Pass an `InputRef` with `kind` and its exact natural `key`. A `conflict_group` or `student_group` reference also carries `department` and `program`. For an edit, supply named fields in the patch. For example, a section faculty assignment writes the section's entire instructor list. Availability windows and preference lists are complete logical values, so opening two editors for the same list still addresses one optimistic before-value. For repeated updates to an existing entry, the library builds on its staged after-value and retains the before-value captured on its first edit. A staged rename remains addressed by the original key up to commit.

Use `draft` session events to render the draft state and `stale` events to bring a new overlap to the user's attention. `watchInspection` continues to report the verified data, while `readInput` and the draft preview expose pending edits. In a form that needs an explicit Save, open a batch before sending edits as the user changes values. Render the preview for review. Offer the user a choice to refresh the captured before-value or withdraw the edit. Refresh keeps the complete desired value, including fields the other client changed. A delete already reflected in the synchronized base or an after-value already present is dropped on refresh. An occupied rename destination must be resolved before refreshing the rename.

A rejected single edit remains available for refresh, retry, or rollback. An indeterminate transport failure freezes the draft; retrying `commit()` sends the same operation ID and request bytes. Processing and synchronization continue through the normal update path if the server had accepted the first attempt.

Inspection scope selects what the UI displays. The client refreshes the session’s account name at the verified root, so faculty renames preserve local authorization decisions. The session evaluates edit authority from the authenticated account, acting role, and current policy. A draft may address any readable natural key, including a section outside the selected view that the actor has explicit permission to edit.

Placement drafts
----------------

`session.destinations(meeting)` evaluates every prepared slot and room combination for the selected physical meeting against the same prospective placement. The room is null for roomless activities. Empty domains return no targets. Finish identity renames before exploring. Each row contains `section`, `slot`, `room`, `displaced` physical keys, `broken_matches` (hard exact-match sources) and `score_delta` relative to the current draft. A trial can be inadmissible. Recompute after changes. Pass a chosen row to `reviewMove` for the complete transaction and permission checks. No trial stages changes.

`session.score()` returns null without a placement, otherwise the whole-term `levels` and `violations` including draft changes. Each violation supplies `priority`, `message` and related physical `meetings`. Count one entry per penalty, including each unplaced activity. Minimize the 50 counts in order, with unplaced at level zero, curriculum at 1–9 and effective preferences at 10–49. Score and destination calls require a live session and an open draft if present. Catch projection errors and show the draft decision.

`session.reviewMove(edit)` proposes a single change against the verified placement with any staged edits applied and includes explicit unplacements for every conflicting incumbent. The normal transaction review checks the entire proposal before it can be staged. Drafts containing identity renames use explicit batch review to address their exact write keys.

`session.reviewPlacement(edits, initialize)` evaluates an explicit list of assignment changes against the current verified root and any existing input draft. Each change supplies an activity's section code and a destination slot with an optional room. A null slot explicitly unplaces it. Set `initialize` when creating the first placement. With `{ forSolve: true }` as the third argument, review allows an authorized intermediate draft to be staged while deferring its score checks. Use ordinary review before saving. The session captures before-values. A review returns the root, proposed writes and the complete transaction decision, including the score delta. Personal-placement score failures identify a worsened curriculum priority or a change outside the actor’s preferences.

`session.stagePlacement(review)` stages the exact accepted candidate while its root and source draft still match. Placement and input edits share one draft and one commit. Run `reviewDraft()` again after subsequent edits and before Save. A concurrent change can still cause Save to fail.


`session.refreshPlacement()` synchronizes and acknowledges changed assignment before-values while keeping the desired destinations. It drops changes already reflected in the synchronized schedule and clears the score and eligibility review. Review the resulting draft again before submitting it.


Solver runs
-----------

`session.watchSolvers(signal?)` streams worker availability, supported engines, effective resource limits for the acting role, and visible active run IDs. Select a worker and call `session.startSolve({ worker, source, sections?, personal?, settings })`. Choose `"live"` or `"draft"` explicitly. An omitted or empty activity list selects the caller's authorized scope. Settings include `engine`, `seconds`, `memoryBytes`, optional `improve` and `dfsDepth`, and the college-only SAT options `stopAfterPriority` and `minimumHallpasses`.

`session.watchSolve(id, signal?)` streams status and yields one terminal event. A status provides the run phase, effective limits, elapsed time, current and peak memory, and the best score or completed SAT priority when available. A terminal event can include a candidate even after cancellation or a resource limit. `session.cancelSolve(id)` requests a graceful stop. Ignoring or aborting the observation stream leaves the run active.

When the root and draft still match, a terminal candidate gets staged in the initiating session's draft and the terminal event reports `staged: true`. If the context changed, review the candidate's edits with `reviewPlacement` before staging. Pass `true` for the second argument when creating the first placement. Use the ordinary draft controls to inspect, alter, discard or commit the staged result.


### Partial SAT candidates

When the entire selected set cannot fit, SAT automatically searches for the largest feasible subset. Progress may show phase `coverage`. Use the terminal `SolveStatus.coverage` field to identify a partial candidate, including when phase is `complete`. It is null on ordinary runs and when the observer cannot receive the candidate. A short run may skip visible progress events.

*   `total` and `placed` count physical meetings across the whole timetable. Show the maximum as proven only when `optimal` is true. An interrupted run may still return an admissible checkpoint. The solver evaluates the full score but optimizes only coverage. Another candidate can omit different meetings.
*   `fixed_absences` lists the section key and reason for each already fixed omission, including empty domains and scope restrictions. These do not enter the optimized omission count.
*   `omissions` gives each omitted movable `section`, any `restricted_rooms`, and grouped `trials`. Counts satisfy `placed + fixed_absences.length + omissions.length === total`.
*   Each trial lists equivalent `options` with a slot and nullable room. Each `displaced` item supplies the affected section, its candidate slot and room, whether it is fixed and all applicable reasons. `required_matches` gives each violated exact-time rule by source and target keys. The trials are independent previews against this candidate. No displacement from a trial is staged.
*   Use the captured draft's meeting names to show the report. Candidate edits follow ordinary rename handling. Keep the coverage notice with the draft and review changes to existing placements before saving. Scope, score and authorization checks apply as usual.


Account authority
-----------------

Use `session.allowsAction("ChangeOwnPassword", "account/" + account)` to display self-service controls and `AdministerPassword` on the same resource for administrator controls. The evaluator reads the synchronized grant and selected role. `session.setPassword(account, password)` submits a fresh server decision. A null password requests an administrator clear.

Policy administration
---------------------

Call `session.reviewPolicy(changes)` with typed policy changes. Show the returned prospective state, including recipients, scopes, actions and issuers. On confirmation, call `session.applyPolicy(review)` with that same review. Retry an unknown outcome with the same review. Review again after a concurrent policy change. See `PolicyChange` for the supported department access, closure, college role, protected score, grant and restriction operations.


Faculty workload
----------------

`session.workloads()` returns a `FacultyWorkload` per visible faculty member from the published snapshot. Refresh on scope and update events. Each row identifies `faculty`, nullable `minimum` and `maximum`, itemized `teaching` (section and nullable credits) and `releases` (description and credits). `teachingCredits`, `releaseCredits` and `total` include known contributions across all departments. When `incomplete` is true, display teaching and combined totals as lower bounds. Each primary registration contributes once, divided equally across its roster, including unscheduled offerings. Lints compare the combined total to the unchanged bounds.

Edit the faculty record's `releases` array as a whole. Each entry requires a nonblank description and finite positive credits. Send an empty array to clear it. Use `FacultyWorkload` for bounds and releases, `FacultyIdentity` for optional `first_name`, `middle_initial`, `last_name` and `position`. The reviewed faculty name remains the key.


Term lints
----------

Use `session.lints()` for a synchronous list or `session.watchLints(listener)` for an immediate result and subsequent changes after synchronization or scope selection. Each finding carries a stable row key, rule kind, integer priority (higher first), message, primary subject, and related natural-key references shaped as `{kind, key}`. Group by kind and link using the typed references. Scope membership uses the subject, including cross-listed aliases of a shared section. Workload totals include all assignments even in narrow views. Lints are advisory and do not affect edits, placements or solver scoring.

Section inputs expose nullable `credit_hours`, `workload_credits`, `contact_hours`, `schedule_type`, `enrollment_classification` and `delivery_method`. Use null for inheritance. Inspection shows effective values. Read the input for explicit decisions. When adding a physical meeting, omit both `slots` and `slot_tags` to request the recommended core tag when available. The client uses the unique core option, a compatible hint for a single named room without room tags, or the rule’s explicit core default. No automatic selection applies to aliases, online sections, half terms or Hurricane listings. Explicit arrays, including empty ones, preserve the caller’s selection.

Review `section.override` for conflicts with catalog values and `section.clarification` for selections within ranges or choices and values filling catalog gaps. Unresolved values emit `section.unknown_` followed by `credits`, `workload`, `contact_hours`, `schedule_type`, `enrollment_classification` or `delivery_method`. Use the exported `sectionDetails(section, course)` with the input values from `readInput`. It returns effective `credits`, `hours`, `workload`, `schedule`, `classification`, `delivery`, expected weekly `minutes`, `tags` and `defaultCore`. Each optional `tags.early`, `tags.core`, `tags.late` and `tags.evening` lists alternative tag names. Check that the desired tag exists in the term before offering it. An absent `defaultCore` leaves the choice to the caller.

Review `section.contact_time` for weekly minute mismatches and `section.mixed_contact_times` for different weekly totals in the prepared domain. Authored selectors can trigger `section.narrow_slot_tag` for a strict subset of a standard tag, `section.mixed_slot_patterns` for incompatible alternatives and `section.nonstandard_slot_tag` for other nonstandard selections. These findings are advisory.

An authored preference remains editable when it cannot apply to the current timetable. Inspection marks requests with no effective priority as inactive. Show `preference.inactive` with the faculty member, request position and description. A target with no eligible members uses the more specific `preference.unmatched_target`. When balancing is deferred, show the faculty diagnostic instead of one inactive finding per request.


Multiple meetings
-----------------

`summary().sections` counts registration listings, including whole-section aliases. Inspect `sections` for teaching assignments and workload and `meetings` for physical activity. A bare code addresses a listing. A local membership such as `CS 2810-01.1` identifies the first meeting of that listing. Read its `section_meeting` record's `meeting` field for the physical key. A shared meeting has several local selectors and one assignment. Placement and solve selections use numbered keys. In assignment edits and coverage results the field named `section` identifies a physical meeting.

    await session.editInputs(addSection("CS 2810-01",
        { department: "Computing", course: "CS 2810", faculty: ["Ross Example"] },
        { rooms: ["Room A"], requires_room: true, slots: ["M0900"] }))

`editInputs(writes)` stages a group together or submits one transaction outside a draft. Use the exported constructors below. Arrays in patches replace entire fields. Review existing effects before replacing them.

*   `addSection(code, fields, first = {})` builds a registration, its first membership and a meeting numbered 1. Unscheduled sections and aliases with `primary_section` have no independent meeting. Rename the section to rename owned meetings and their references.
*   To transfer ownership as a college administrator, rename the `meeting` record to the local key of an existing participant. The physical assignment, meeting grants and exception endpoints follow it. Membership selectors and participant placement grants stay with their listings.
*   `addMeeting(code, fields = {}, participation = {})` builds a meeting and its owning membership. Supply a stable numbered code. Keep gaps on deletion. Use `sectionDetails(section, course, meeting)` for component bell defaults.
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
