Marmot UI integration
=====================

Build each screen around one Marmot client session. Start with sign-in and a live course list, then add an editor for one object. Use the [client API reference](api.md) for workflows and the [deployed TypeScript declarations](../static/marmot.d.ts) for exact arguments, results and events.


Sign in and show courses
------------------------

    import { connect } from "https://marmot.russross.com/static/marmot.js";

    const endpoint = "https://marmot.russross.com";
    let session = await connect(endpoint, { remember: localStorage });
    if (session.account === null) showLoginForm();
    else session.watchInspection({ kind: "courses" }, renderCourses);

Restore sign-in on startup. On form submission close the anonymous session and call `session = await connect(endpoint, { credentials: { account, password }, remember: localStorage })`. Supply `actingRole: "college-admin"` inside credentials when the user selects that role. Show a connecting state until the promise resolves and display errors at the form. Subscribe to views on the new session.

Sign-in lasts 90 days from login. The library saves the bearer token and role for this endpoint. Use a dedicated trusted UI origin because its scripts can read local storage. Omit `remember` on shared devices. Omit both options for anonymous browsing.

Call `session.close()` when leaving the view. For explicit sign-out or account changes, finish or discard pending work, call `await session.logout()` and clear the views. Show any revocation failure to the user. Signing out revokes this login across tabs and preserves other independent sessions.

The JS module loads its adjacent WASM file. When bundling locally, keep the [JS module](../static/marmot.js), [WASM file](../static/marmot_browser_bg.wasm) and adjacent declaration files from one build together. For a UI with a Content Security Policy, allow the Marmot origin for scripts and connections and permit WASM compilation.


Keep a screen current
---------------------

*   Populate the view picker from `session.scopes()`. Pass the selected descriptor to `selectScope`. Finish the draft before switching scope.
*   `watchInspection` calls the renderer immediately and again when the result changes. Replace the displayed rows each time. Call `stopCourses()` when leaving the screen or replacing the query.
*   Use `watchLints` for advisory findings. Group by kind, sort by descending priority and link the supplied subject and related references. Keep inactive preferences in their stated order and show `preference.inactive` alongside the corresponding request. Changes to assignments or eligibility can make a request applicable again.
*   Read `session.connection` on entry. Use `subscribe` for later connection, update, scope, draft and stale events. During reconnection, keep the last rows visible and show the connection status. Dispose of the subscription on teardown.


Department Objectives and workload
----------------------------------

Use the same section records in Department Objectives and the timetable. Chairs assign instructors. The solver places physical meetings. Display all instructors in each roster. Offer multi-select editing or leave team rosters read-only and direct edits to the REPL. Saving an unrelated field must preserve the complete roster.

Use [faculty workloads](api.md#faculty-workload) for the faculty step. Read `session.workloads()` on entry and on scope or update events. Display teaching, non-teaching releases and the combined total alongside the original bounds. Show “at least” for incomplete totals. Edit releases on the faculty record, for example `fields: { releases: [{ description: "Program director", credits: 3 }] }`. This replaces the list. Preserve every other entry when modifying one release.


Meetings and sections
---------------------

Use a single room and time editor for ordinary sections. Call `session.editInputs(addSection(code, fields, first))` to create a registration and its default meeting. Each meeting has its own key, starting with `.1`. Keep teaching assignments and workload on the registration. Use `addMeeting` or `supplementalInstruction` for later meetings and `sectionDetails(section, course, meeting)` for component bell rules.

For a shared meeting show each affected listing and edit the physical owner once. Show the attendance override separately from the teaching roster. Put a faculty overlap exception on the meeting excluded from that person's preferences. Review the reason and incomplete placements in lints. See [multiple meetings](api.md#multiple-meetings) for selectors, fields and defaults.


Edit and save
-------------

1.  Call `session.begin()` when opening an editor. One session holds one draft. Use the same sequence for a single-edit autosave, with the UI performing the Save step automatically.
2.  Read the object with `session.readInput(ref)`. A reference uses the input kind and natural key. Inspection row keys are opaque. Stage changes with `await session.editInput({ action: "edit", ref, fields })`. Use the typed add, rename or delete variant for those operations. For section entry, show inherited course values as hints. Save null for inheritance and omit both time selector arrays to request a core default on creation. Use the exported `sectionDetails(section, course)` on the input values to show expected weekly minutes and tag choices by time band. Offer each available tag as a separate choice. Check `defaultCore` for the recommendation.
3.  Render pending values from `readInput` and differences from `session.preview()`. Inspection lists continue to show published values. On draft or synchronized updates, reevaluate the Save control with `session.reviewDraft()`.
4.  Enable Save for an open draft with an `accepted` review. A null review means there is nothing to submit. For `denied`, show the action and resource when supplied. For `conflict`, show the affected keys. For `invalid` or `personal-score`, show the message. For `protected-score`, show the priority and before/after counts.
5.  Save with `await session.commit()`. Disable editing while submitting or refreshing. A resolved `saved` confirms the write. Let the inspection subscription update the list. Cancel an open draft with `session.rollback()`.

If another user changes an edited object, show its captured, current and proposed values from the draft preview. Let the user withdraw that edit with `rollback(ref)` or keep its complete proposed value with `await session.refresh(ref)`, then review again. Refresh can replace fields changed by the other user. If commit throws, inspect the draft state. An open draft can be corrected and reviewed again. For `outcome-unknown`, offer Retry using `commit()` on the same session and draft.


Choose available actions
------------------------

Use `session.allowsAction(action, resourceKey)` for a specific control. For example, check `allowsAction("FacultyPreferences", "preferences/" + facultyName)` before offering preference edits and `allowsAction("ChangeOwnPassword", "account/" + account)` before offering a password change. Recheck on synchronized updates. Scope selects visible data. Review the complete draft to decide whether its combined changes can be submitted.

For timetable moves, begin a draft, call `reviewMove(edit)`, show the proposed changes and decision, and pass the accepted review to `stagePlacement(review)`. Use the same Save and Cancel controls. The [API reference](api.md) also covers solver candidates, policy review and password changes.


Review a partial SAT result
---------------------------

Check `status.coverage` on the terminal event from `watchSolve`, even when the run completed successfully. Keep this notice visible with a staged partial result. For example, when `optimal` is true and there are no fixed absences:

> **470 of 475 meetings placed.** Five meetings must remain unplaced under the current rules. Another schedule could leave out different meetings. The solver maximized the number placed. It did not optimize curriculum conflicts or faculty preferences.

When `optimal` is false, show the achieved count and say that more meetings may fit. Show fixed absences separately. For each omitted meeting, let users expand the room and time options and see the affected sections, instructors, rooms and all other reasons together. Mark fixed meetings and link to their schedules. Show which assignments the candidate would change or remove before Save. Trial displacements are explanatory only. See the [report fields](api.md#partial-sat-candidates).


When a screen needs more from the client
----------------------------------------

If the public API cannot express a screen action or provide a value the designer needs, bring the mismatch back to the Marmot maintainer. Give the user gesture, the session calls and typed results available today, the missing behavior, and the smallest interface change that would support the flow. For example, if a course list must open an editor but the row exposes only an opaque key and display text, request a typed input reference on the row. Keep display text out of identity and permission decisions.


Course catalog records include short titles, descriptions, course workload, contact-hour ranges, schedule type, enrollment classification, delivery method, required-course status, and detailed rotations. See the [API reference](api.md) for field definitions.
