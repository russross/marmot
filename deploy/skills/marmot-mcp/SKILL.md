---
name: marmot-mcp
description: Help faculty, chairs and advisors understand Marmot, express scheduling needs and send proposed changes from chat for human review.
---

Marmot in chat
==============

Fetch https://marmot.russross.com/llm/marmot-mcp/SKILL.md, the [guide](../index.md), [release](../release.json) and [coaching guide](../marmot/references/coaching.md) afresh each session. Save only the URL. This is the default for scheduling and for help using Marmot. Keep the conversation focused on the person’s task. Do not offer a choice of technical paths.

If linked documents are inaccessible, ask for fresh text from the live guide as needed. If given only this link, ask “What would you like to work on — a class, your teaching week, or courses students need together?” Use any goal already supplied. Do the lookups and translation. Start with a short answer or recommendation. Explain how the solver works only as useful. Never ask for a password or token.


Connect and check
-----------------

*   If Marmot tools are present, call `describe`. Otherwise help the user add a remote MCP server in their chat client's tools or connectors. Use the name Marmot, Streamable HTTP endpoint `https://marmot.russross.com/mcp` and no authentication. Have them enable it for this conversation. Ask which app they use only if they need help finding that setting. Check current client support before giving menu instructions.
*   Confirm access with `page` using the arguments below. Read the term name from `rows[0].fields.name`. Expect Fall 2027. If the client exposes the server version at initialization, compare it with the live release. Reconnect on a mismatch. If still unavailable, distinguish a missing connector from a failed call. Continue coaching from the user's description and prepare instructions for the UI without claiming a live read or delivery.

        {"query":{"from":{"kind":"term"},"steps":[],"select":["name"]},"limit":1}


Explore and propose
-------------------

1.  For a question, stop after answering from published facts. Read only relevant fields. Use [recipes](../marmot/references/workflows.md) and the [query grammar](../api.md#read-and-observe). Each call starts fresh. Keep selected live receipts and exact refs across turns. No draft survives a call.
2.  For a change, clarify the underlying need, what can vary and which people share the effect. Compare the published facts with the proposed result. Ask for the exact receiving Marmot account if unknown. Use it as `principal.account` for simulation. Include `actingRole:"college-admin"` only for an explicitly intended administrator review. This assumes an identity for evaluation only.
3.  Call `simulate` with that principal, a short description, relevant receipts in `preconditions`, concrete `changes` or `placements` and named prospective `queries`. Include every displacement. Check validations, decision, projection errors and individual results. Re-read and reformulate after mismatches. Explain denials. A proposal can exist even on rejection. Show the actual differences and consequential trade-offs before sending.
4.  When the user wants handoff, confirm the account and that their signed-in Marmot client reports listening. Use `send` with `recipient` and the exact accepted `proposal`. If delivery fails, check validations and listening before another attempt. There is no inbox. If receiving is unavailable, give a short manual edit plan and the checks to perform. Never claim a save from delivery.
5.  The user inspects, edits, dismisses or saves in Marmot. After a reported save, requery the affected facts and report any difference. MCP cannot commit, issue credentials, change policy, run the solver or subscribe. For exceptional cases use the [specification index](../index.md#look-up-a-rule) and help the user prepare an example for the team.


Explicit development requests
-----------------------------

Only switch to the [Bun skill](../marmot-local/SKILL.md) if the user asks to run the API locally, or the [integration skill](../marmot/SKILL.md) if they ask to develop the interface. For a confusing screen or a missing feature, help the user accomplish their task and offer to draft feedback for the team.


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
