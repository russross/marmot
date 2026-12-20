Marmot release
==============

2026-12-19.1
------------

The server assigns opaque decimal strings to `section_meeting.meeting_id` and, while shared, `meeting.join_id`. Keep them as strings. Omit them from patches and new records. Preserve returned IDs in whole-record replacements and preconditions. Read the committed snapshot for newly assigned IDs. Resolve saved IDs to current selectors with `live.meetingSelector({meetingId})` or `live.meetingSelector({joinId})` before addressing records by code. Display section names and footnotes instead of IDs.

Each `section_meeting` can narrow the common options through `rooms`, `room_tags`, `slots` and `slot_tags`. Combine alternatives within a member and intersect across members. Leave both lists for a dimension empty to accept all common options. Supply empty arrays for new fields in whole-record clients. Patches can omit unchanged fields.

Use `draft.joinMeetings(meetingIds, options)` to stage a join using saved component IDs. Put the longer component first for containment. Use `draft.dissolveMeetingJoin(joinId)` to stage dissolution of all current members. Unknown IDs fail before staging. Review and commit the resulting draft through the usual transaction workflow.
Read the verified join with `from("prepared_join", joinId)`. Select `manager`, `cross_listed` or `contained`, or traverse `components` to the memberships with stable meeting IDs. A newly formed join appears after the server assigns its ID.


Use `joinMeetings(codes, {manager, reason, crossListed})` to stage an exact join of existing ordinary components. Supply the activity selector first and retain that order for `dissolveMeetingJoin(codes)`. The manager needs `ManageMeetingJoin`. Each component keeps its own ID and requirements. Review placement changes and score protection in the same draft. Changing a roster or an attendance exception still needs separate authority.

Placement reviews carry meeting and membership before-values through proposal transfer and commit. Discard and restage when either precondition changes. Standard clients add these checks automatically.
Standard clients send stable meeting IDs for existing placement components. Direct wire callers can use `meeting-id:<id>` or `join-id:<id>` in the assignment section field. Committed assignment records keep their current selectors.
Membership edits send their stable meeting IDs. Joined meeting edits send the join ID. Direct wire edits can also identify any existing authored meeting by its meeting ID. New records continue to use selectors.



For a contained pair, pass the longer component first and set `relation: "contains"` in `joinMeetings`. Both require rooms. The shorter membership has `contained: true` and its prepared row names the longer component in `contained_by`. Existing memberships default to false. A destination’s `paired` field gives the other selector and slot as a two-element array. Pass the complete destination to `reviewMove` to retain that choice. Without a paired slot the first compatible option is selected. Explicit placement batches must leave both placed together or both absent.

Set `meeting.manager` to a participating department in the same transaction that introduces a second department. With one department the manager defaults to that department. The current manager can hand off placement and room and time choices by changing this field to another participating department.

Section queries now support `section.footnotes` and the inverse `footnote.listing`. Each derived footnote provides a category, summary, detail and related section references. The browser prepares scheduling authority when accepting a verified snapshot. An invalid policy projection prevents replacement of the previous verified view.

Remove `department` from section writes and field selections. Follow `section.owner` or use `from("department", "Computing").via("sections")`. Transfer ownership on the course.

For `departmentAccess`, use `AppointPeerEditor` for `peerEdits` and `AppointPreferenceEditor` for `ownPreferences`. New chair bundles include both actions. Review existing chairs before granting either action. Specify `source` with the issuing grant name when multiple sources qualify. Omit it in administrator mode.

Closure state is evaluated by Cedar from the prepared term and department entities. Closure configuration and its client fields are unchanged.
Cedar checks requested scheduling administrator mode against committed administrator membership. Client mode selection and session fields are unchanged.

Local faculty appointments check the recipient’s committed department membership in Cedar. Existing appointment request fields are unchanged.
Prepared snapshots include grant provenance in Cedar. Existing grant and revocation payloads continue to carry the same fields.
Placement and physical option checks follow the prepared join’s manager. The client continues to use the same placement and option fields.




Inspect `review.revocations` before committing. Each entry includes the removed grant, its removed ancestor names in `sources` and surviving grants for the same recipient and action in `remaining`. Compare scopes and restrictions before reporting lost access. The review binds the complete resulting policy state.

Remove `primary_section` from reads and writes. Each cross-listed registration has its own roster and workload. Read `meeting.cross_listed` and follow memberships. Instructor `link` and `unlink` in `draft.stage` update all directly cross-listed sections by default. Add `scope: "section"` for a single registration. Direct section patches affect only that section. Review all resulting roster changes together. An unauthorized change rejects the transaction. Former aliases start with zero section workload. Keep the original allocation on the former primary. Placement and physical options use the managing department.

Address anti-conflicts by program and local name, for example `at({kind: "anti_conflict", department: "Computing", program: "Computer Science", key: "CS 1030 and CS 1400 overlap"})`. Use `program.antiConflicts` to enumerate rules. The source `section` can occur in multiple independent rules. Replace source-based keys in reads, writes and cached selections.

Storage 14 moves join identity, manager and cross-listing designation into a separate SQLite table. The published wire fields are unchanged. Standalone meetings retain their existing scheduling metadata.
Storage 15 stores join membership by stable meeting ID, including the contained member. The published membership record still has its current scheduling selector. Standard clients require no additional changes.
Storage 16 binds saved placements to stable meeting or join IDs where the activity exists. SQLite retains the original selector for unresolved historical assignments and the snapshot still publishes current selectors. Client changes are unnecessary for this migration.
Storage 17 stores the join’s scheduling component by stable meeting ID. Published selectors are unchanged. Use manager handoff in place of a meeting-record rename.




Storage 13 and authorization schema 10 add individual teaching allocations. Section reads include `allocations`. Update whole-record writers to preserve this list. Patch clients need no changes unless editing allocations. A roster patch removes departed instructors’ overrides. New chair grants include `RemoveInstructor` and `EditAllocation`. Review existing grants before assigning these permissions. The new authorization version changes the verified root. Refresh snapshots and review pending drafts against the new root.

Use matching versioned clients. Reload the browser or refresh matching JS and WASM together for Bun. Reconnect hosted clients. To display annotations, add `.include("footnotes", "summary", "detail")` to a section selection. Existing meeting and membership keys still apply.


Authorization configuration
---------------------------

Use the existing policy review and commit workflow for `setRoleConfiguration`, `installCustomPolicy` and `removeCustomPolicy`. Read definitions, assignments and memberships from `authorization.roles`. Read static Cedar policies and their authors from `authorization.custom_policies`. Treat role configuration as a complete replacement and retain any existing entries that should survive. Clients that only use direct grants or appointment presets can continue using those operations.



2026-12-17.1
------------

`meeting.conflicts` and `section_conflict.meetings` now include direct physical pairs in both directions. Grouped conflicts retain their existing participants. Queries, watches, counts and read receipts using these relationships can change. Signatures, stored records, scoring and placement are unchanged.

Reload the browser or fetch fresh JS and WASM together for Bun. Reconnect hosted tools. Re-run affected queries and review proposals with changed preconditions. Remove any workaround that separately appends direct pairs to traversal results. Clients using the standard [conflict query](marmot/references/workflows.md#check-all-conflict-pairs) need no code changes.


2026-12-16.3
------------

[Scheduling client](api.md) with semantic queries, read receipts, ordinary draft transfer, account-directed proposal delivery and dependent sessions. Browser, local Bun and hosted MCP access share this release. Storage version 3 and authorization schema 8.
