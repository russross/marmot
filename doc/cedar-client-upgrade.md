Cedar client upgrade
====================

Release candidate `2026-12-19.1` following `2026-12-17.1`. See [client changes](../deploy/changes.md) for the additive section footnote query. No release or live migration yet. Storage 18 stores joins and membership separately, binds placements to stable IDs, and adds reviewed authorization configuration. It uses authorization schema 10 and nullable workload allocations. Whole-record writers must preserve `section.allocations`. Patch writers may omit it to preserve retained allocations. Remove `department` from section writes and field selections. Follow `section.owner` or use `from("department", "Computing").via("sections")`. Transfer ownership on the course.

For `departmentAccess`, use `AppointPeerEditor` for `peerEdits` and `AppointPreferenceEditor` for `ownPreferences`. New chair bundles include both actions. Review existing chairs before granting either action. Specify `source` with the issuing grant name when multiple sources qualify. Omit it in administrator mode.

Inspect `review.revocations` before committing. Each entry includes the removed grant, its removed ancestor names in `sources` and surviving grants for the same recipient and action in `remaining`. Compare scopes and restrictions before reporting lost access. The review binds the complete resulting policy state.

Remove `primary_section` from reads and writes. Each cross-listed registration has its own roster and workload. Read `meeting.cross_listed` and follow memberships. Instructor `link` and `unlink` in `draft.stage` update all directly cross-listed sections by default. Add `scope: "section"` for a single registration. Direct section patches affect only that section. Review all resulting roster changes together. An unauthorized change rejects the transaction. Former aliases start with zero section workload. Keep the original allocation on the former primary. Placement and physical options use the managing department.

Address anti-conflicts by program and local name, for example `at({kind: "anti_conflict", department: "Computing", program: "Computer Science", key: "CS 1030 and CS 1400 overlap"})`. Use `program.antiConflicts` to enumerate rules. The source `section` can occur in multiple independent rules. Refresh verified state after upgrade. Keep current meeting identities and role selection. Review grant changes before appointing chairs. Rebuild JS and WASM together to test locally. Keep using the [released change log](../deploy/changes.md) for live integrations.


Preparing for the identity migration
------------------------------------

These instructions describe the [accepted target](../spec/authority.md). Do not send the new shapes before the identity migration.

| Existing client assumption             | Required change at cutover                                                  |
|----------------------------------------|------------------------------------------------------------------------------|
| A roster is a list to replace          | Compute teaching additions and removals by section and faculty identity.      |
| Instructor shares always sum to total  | Render the effective share and optional override. Preserve explicit zero.     |
| Meeting key parses as section.number   | Retain the opaque integer losslessly. Resolve joins from relationships.      |
| First participant controls scheduling  | Read the join manager for placement and all member options.                  |
| A placement belongs to a listing       | Address the standalone meeting or entire join exactly once.                   |
| A role implies a fixed set of actions  | Ask for the concrete operation and retain the current acting context.         |

Show the common single meeting inline. Label joins by participating sections. Show each member’s own registered times. Report the explicit cross-listing reason on submission. If the intersection is empty, show the diagnostic and all affected unplaced meetings together. Keep internal identifiers out of ordinary display. A section rename no longer requires rewriting meeting IDs. Treat removal of a participant, handoff and deletion as distinct operations. An assignment's workload override belongs to the instructor's home department. Do not infer that permission from the ability to change the roster.

Before upgrading, save outstanding draft intent and stop submitting changes. After the coordinated release, refresh the browser or fetch the matching JS and WASM together, reconnect hosted clients and obtain a fresh verified snapshot. Reconcile pending operations against receipts before retrying. Rebuild pending proposals from the reviewed identity mapping and current relationships. Never parse old meeting keys to guess new IDs or silently replay a whole roster over newer data.

Recheck placement mobility, permissions, affected appointments and scores. If an operation fails, retain the draft and show the affected operation and resource. A change to appointment authority can remove downstream access. Display the server's current revocation preview before confirming. Refresh review on changed effects. A local preview cannot guarantee acceptance on a newer root.


Meeting identity and management
-------------------------------

The server assigns opaque decimal strings to `section_meeting.meeting_id` and, while shared, `meeting.join_id`. Keep them as strings. Omit them from patches and new records. Preserve returned IDs in whole-record replacements and preconditions. Read the committed snapshot for newly assigned IDs. Continue to address records by code. Display section names and footnotes instead of IDs.

Each `section_meeting` can narrow the common options through `rooms`, `room_tags`, `slots` and `slot_tags`. Combine alternatives within a member and intersect across members. Leave both lists for a dimension empty to accept all common options. Supply empty arrays for new fields in whole-record clients. Patches can omit unchanged fields.

Use `draft.joinMeetings(meetingIds, options)` to stage a join using saved component IDs. Put the longer component first for containment. Use `draft.dissolveMeetingJoin(joinId)` to stage dissolution of all current members. Unknown IDs fail before staging. Review and commit the resulting draft through the usual transaction workflow.
Read the verified join with `from("prepared_join", joinId)`. Select `manager`, `cross_listed` or `contained`, or traverse `components` to the memberships with stable meeting IDs. A newly formed join appears after the server assigns its ID.


Use `joinMeetings(codes, {manager, reason, crossListed})` to stage an exact join of existing ordinary components. Supply the activity selector first and retain that order for `dissolveMeetingJoin(codes)`. The manager needs `ManageMeetingJoin`. Each component keeps its own ID and requirements. Review placement changes and score protection in the same draft. Changing a roster or an attendance exception still needs separate authority.

Meeting and join IDs are persisted. Local queries, placement destinations and new records still use numbered selectors. Persist IDs and use `live.meetingSelector({meetingId})` or `live.meetingSelector({joinId})` to resolve the current selector for local operations. An absent ID returns `undefined`. The draft view resolves against its own snapshot.

Placement reviews carry meeting and membership before-values through proposal transfer and commit. Discard and restage when either precondition changes. Standard clients add these checks automatically.
Standard clients send stable meeting IDs for existing placement components. Direct wire callers can use `meeting-id:<id>` or `join-id:<id>` in the assignment section field. Committed assignment records keep their current selectors.
Membership edits send their stable meeting IDs. Joined meeting edits send the join ID. Direct wire edits can also identify any existing authored meeting by its meeting ID. New records continue to use selectors.



For a contained pair, pass the longer component first and set `relation: "contains"` in `joinMeetings`. Both require rooms. The shorter membership has `contained: true` and its prepared row names the longer component in `contained_by`. Existing memberships default to false. A destination’s `paired` field gives the other selector and slot as a two-element array. Pass the complete destination to `reviewMove` to retain that choice. Without a paired slot the first compatible option is selected. Explicit placement batches must leave both placed together or both absent.

Set `meeting.manager` to a participating department in the same transaction that introduces a second department. With one department the manager defaults to that department. The current manager can hand off placement and room and time choices by changing this field to another participating department.


Authorization configuration
---------------------------

Use the existing policy review and commit workflow for `setRoleConfiguration`, `installCustomPolicy` and `removeCustomPolicy`. Read definitions, assignments and memberships from `authorization.roles`. Read static Cedar policies and their authors from `authorization.custom_policies`. Treat role configuration as a complete replacement and retain any existing entries that should survive. Clients that only use direct grants or appointment presets can continue using those operations.
