Start with Marmot
=================

Marmot schedules one university term. This site serves the shared **Fall 2027** timetable. Use local drafts to preview changes against the live timetable. Save only scheduling changes the user has authorized for publication.

**Start with the [scheduling skill](marmot-mcp/SKILL.md) by default.** Use it for chairs, faculty and advisors, including help with the interface. If the user supplied only a link, ask what they’d like to work on in the schedule. Otherwise start with their request. Handle setup and lookups, ask for one decision at a time and explain as much as the user wants. A chat assistant can explore changes and send a proposal to a listening Marmot client for the user to review and save.

Share https://marmot.russross.com/llm/ as the starting point for everyone. Bookmark that URL or a specific skill. At each new session fetch the live skill, this guide and the [release](release.json) afresh, even if the release number looks familiar. Documentation can change independently. Read the [change log](changes.md) when the release changes. Never vendor these files, bundle a frozen client or use an old installed skill as the authority. If an agent cannot open a link, try a direct HTTPS fetch if available. Otherwise have the user open the current skill in their browser and share its text for this session. Say what could not be verified.


From a request to a decision
----------------------------

“Move the lab to Tuesday” might mean a broken room, a preference, or a required course that overlaps. Find out which before changing the timetable. The [coaching guide](marmot/references/coaching.md) works across all three paths. It covers trade-offs, exceptions and how to describe an unmet need to administrators and developers.

Marmot keeps what people **ask for** separate from what the schedule **currently does**. A chair assigns instructors and offers possible rooms and times. Marmot works out which choices remain usable. A solver or a person can propose placements. Changing the choices can invalidate a placement. Moving a class alone leaves future runs free to move it back. Inspect both effects before saving.


Specialized development tasks
-----------------------------

Use these paths only when the user asks for technical work. Stay with scheduling help if they are trying to use a screen, reporting a problem, or need help connecting their chat.

*   For direct local API work use the [Bun skill](marmot-local/SKILL.md). Start anonymously. Prefer browser review. For direct saves, arrange limited access.
*   For developing the Marmot interface use the [integration skill](marmot/SKILL.md) and [mockup walkthrough](marmot/references/ui.md).


First browser read
------------------

Every open browser view must automatically reflect committed changes that affect the data it displays, including saves from other sessions. Keep a `session.live.watch` or `session.live.watchBatch` subscription active for the displayed data. The client reconciles and verifies published state through anti-entropy, then delivers a replacement when the watched result changes. During reconnect, keep the last verified result visible and show a reconnecting indicator. Verify this behavior with the [two-session check](marmot/references/ui.md#verify-live-updates).

Run this module on a served page. It opens one anonymous session. Use the live module URL as an external import so its companion WASM loads beside it. Revalidate both on reload. Keep the session for the lifetime of the view and release subscriptions on teardown. In the UI, [prompt for a reload](marmot/references/ui.md#prompt-for-a-reload) on a release mismatch at startup or during use.

    <script type="module">
    import { connect, from, release } from "https://marmot.russross.com/static/marmot.js"
    const site = "https://marmot.russross.com"
    const response = await fetch(site + "/llm/release.json", {cache: "no-store"})
    if (!response.ok) throw Error("Could not check the Marmot release")
    if ((await response.json()).release !== release)
        throw Error("Reload the current Marmot client")
    const session = await connect(site)
    const stop = session.live.watch(from("term").select("name"), event => {
        if (event.status === "ready") console.log(event.snapshot.rows[0]?.fields.name)
        else console.warn(event.reason)
    })
    addEventListener("pagehide", () => { stop(); session.close() }, {once:true})
    </script>

Use `session.describe()` for available actions, fields, links and workflows. For a class detail view, follow [meeting conflicts](marmot/references/workflows.md#check-all-conflict-pairs) to explain the rules even when the class is unplaced. See the [query recipes](marmot/references/workflows.md) and [session API](api.md). The [module declarations](../static/marmot.d.ts) refer to adjacent files including [records](../static/records.d.ts), [queries](../static/query.d.ts), [input changes](../static/inputs.d.ts), [drafts](../static/draft.d.ts), [policy](../static/policy.d.ts) and [session types](../static/engine.d.ts). Import runtime functions only from [marmot.js](../static/marmot.js).


Look up a rule
--------------

Read just the relevant specification. These describe design and semantics. Check the live API and catalog for exposed operations. Repository filenames, import procedures and internal wire records in specifications are background for maintainers. If behavior differs, document the example and ask the team to reconcile it.

*   For registrations, teaching loads, alternatives and planning fields see [input data](input.md). For split sections, shared labs, instructor participation or exceptional room use see [meetings](meetings.md).
*   For bell patterns and tag choices see [time slots](time-slots.md). For filtering, inactive requests, curriculum discounts and unplaced classes see [preparation](processed.md).
*   For counting penalties and balancing faculty requests see [scoring](scoring.md). For fixed meetings, partial solutions and proofs see [solver results](solver.md), [search](search.md) and [SAT](sat.md).
*   For screen scope and explaining membership see [workflows](workflows.md), [relationships](relationships.md) and [queries and receipts](queries.md).
*   For submission, delegation and limited logins see [authorization](authorization.md). For review, conflicts, protected scores and proposal transfer see [transactions](transactions.md).


Teaching workload
-----------------

Use `section.allocations` for negotiated instructor credits. Preserve unrelated pairs when replacing the list. A zero override assigns zero teaching credits. Omitting a pair restores the ordinary equal share. Review `section.workload_override` findings and faculty totals before saving.


Section footnotes
-----------------

Include `footnotes` on section queries for a plain-text summary and detail of cross-listings, shared meetings and unusual participation. Show the summary in a disclosure and expand it for details. No footnotes is the ordinary case. Treat the text as descriptive. Use structured facts for edits.

    {"from":{"kind":"section"},"steps":[],"select":["code"],"include":{"footnotes":["kind","summary","detail","related"]}}


Named anti-conflicts
--------------------

Remove `department` from section writes and field selections. Follow `section.owner` or use `from("department", "Computing").via("sections")`. Transfer ownership on the course.

Address anti-conflicts by program and local name, for example `at({kind: "anti_conflict", department: "Computing", program: "Computer Science", key: "CS 1030 and CS 1400 overlap"})`. Use `program.antiConflicts` to enumerate rules. The source `section` can occur in multiple independent rules.


Cross-listed rosters
--------------------

Each cross-listed registration has its own roster and workload. Read `meeting.cross_listed` and follow memberships. Instructor `link` and `unlink` in `draft.stage` update all directly cross-listed sections by default. Add `scope: "section"` for a single registration. Direct section patches affect only that section. Review all resulting roster changes together. An unauthorized change rejects the transaction.


Appointment review
------------------

For `departmentAccess`, use `AppointPeerEditor` for `peerEdits` and `AppointPreferenceEditor` for `ownPreferences`. New chair bundles include both actions. Review existing chairs before granting either action. Specify `source` with the issuing grant name when multiple sources qualify. Omit it in administrator mode.

Inspect `review.revocations` before committing. Each entry includes the removed grant, its removed ancestor names in `sources` and surviving grants for the same recipient and action in `remaining`. Compare scopes and restrictions before reporting lost access. The review binds the complete resulting policy state.


Meeting identity and management
-------------------------------

The server assigns opaque decimal strings to `section_meeting.meeting_id` and, while shared, `meeting.join_id`. Keep them as strings. Omit them from patches and new records. Preserve returned IDs in whole-record replacements and preconditions. Read the committed snapshot for newly assigned IDs. Use selectors in local query references. The standard client sends stable IDs for existing membership edits and joined meeting edits. Display section names and footnotes instead of IDs.

Each `section_meeting` can narrow the common options through `rooms`, `room_tags`, `slots` and `slot_tags`. Combine alternatives within a member and intersect across members. Leave both lists for a dimension empty to accept all common options. Supply empty arrays for new fields in whole-record clients. Patches can omit unchanged fields.

Use `joinMeetings(codes, {manager, reason, crossListed})` to stage an exact join of existing ordinary components. Supply the activity selector first and retain that order for `dissolveMeetingJoin(codes)`. The manager needs `ManageMeetingJoin`. Each component keeps its own ID and requirements. Review placement changes and score protection in the same draft. Changing a roster or an attendance exception still needs separate authority.

For a contained pair, pass the longer component first and set `relation: "contains"` in `joinMeetings`. Both require rooms. The shorter membership has `contained: true` and its prepared row names the longer component in `contained_by`. Existing memberships default to false. A destination’s `paired` field gives the other selector and slot as a two-element array. Pass the complete destination to `reviewMove` to retain that choice. Without a paired slot the first compatible option is selected. Explicit placement batches must leave both placed together or both absent.

Set `meeting.manager` to a participating department in the same transaction that introduces a second department. With one department the manager defaults to that department. The current manager can hand off placement and room and time choices by changing this field to another participating department.
