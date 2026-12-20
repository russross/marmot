---
name: marmot
description: Develop the Marmot browser interface from a mockup, integrate live timetable data and implement review of edits and agent proposals.
---

Marmot UI development
=====================

Start each session from https://marmot.russross.com/llm/marmot/SKILL.md and fetch the live [guide](../index.md) and [release](../release.json). Keep URLs instead of local copies. Use this skill for developing the interface. If given this developer link alone, ask what screen the person is working on. For scheduling or help using a screen follow the [chat skill](../marmot-mcp/SKILL.md). For direct local API scripting follow the [Bun skill](../marmot-local/SKILL.md).


Every open UI instance must automatically show committed changes that affect its view, including saves from other sessions. Render published data from `session.live.watch` or `session.live.watchBatch` throughout the view’s lifetime. These subscriptions deliver the initial result and replacements as the client verifies published changes through anti-entropy. During reconnect, keep the last verified result visible with a reconnecting indicator.


Work with the designer
----------------------

Ask for one screen or user decision if none was supplied. Inspect the mockup or existing UI and read the [screen walkthrough](references/ui.md) and [coaching guide](references/coaching.md). Explain in the designer's terms what can stay, which real case breaks the design, and the smallest change that handles it. Sketch the resulting interaction in everyday language. Handle the code and verification yourself.

For example, keep a single class card for a simple section. If a lab belongs to two sections, show both names on one movable lab. Before a drag takes effect show who else moves. Ask about a UX trade-off only when the choice affects the user's decision. Keep unsupported values readable and bring missing capabilities to the team with a concrete example.


Connect one complete workflow
-----------------------------

1.  Run the [first browser read](../index.md#first-browser-read). Import the live module directly. Check the [declarations](../../static/marmot.d.ts), [API](../api.md), `session.describe()` and [query recipes](references/workflows.md). Check [changes](../changes.md) on upgrades. [Prompt for a reload](references/ui.md#prompt-for-a-reload) on a release mismatch, including during initial connection. Protect unsaved work and unresolved saves. Use the live Fall 2027 site and exercise editing and review in a local draft. Save only scheduling changes the user has authorized for publication.
2.  Show one live selection with its loading, empty, unavailable and reconnecting states. Keep returned refs. Watch the same selection as the user edits. Distinguish published facts from the single local draft. Use current permissions to explain controls.
3.  Preview the whole change including effects outside the screen. Handle concurrent edits, cancellation and explicit Save. Walk through the [proposal receiver](references/ui.md#review-an-incoming-proposal) early so both chat and local agents can hand off to a person. Keep delegated access separate.
4.  Verify [live updates across two sessions](references/ui.md#verify-live-updates), including recovery after a disconnect. Report what the designer can now try, any unsupported control and the next decision in their terms. Never treat a mockup value as permission, a business rule or live data.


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

Use `joinMeetings(codes, {manager, reason, crossListed})` to stage an exact join of existing ordinary components. Supply the activity selector first and retain that order for `dissolveMeetingJoin(codes)`. The manager needs `ManageMeetingJoin`. Each component keeps its own ID and requirements. Review placement changes and score protection in the same draft. Changing a roster or an attendance exception still needs separate authority.

For a contained pair, pass the longer component first and set `relation: "contains"` in `joinMeetings`. Both require rooms. The shorter membership has `contained: true` and its prepared row names the longer component in `contained_by`. Existing memberships default to false. A destination’s `paired` field gives the other selector and slot as a two-element array. Pass the complete destination to `reviewMove` to retain that choice. Without a paired slot the first compatible option is selected. Explicit placement batches must leave both placed together or both absent.

Set `meeting.manager` to a participating department in the same transaction that introduces a second department. With one department the manager defaults to that department. The current manager can hand off placement and room and time choices by changing this field to another participating department.
