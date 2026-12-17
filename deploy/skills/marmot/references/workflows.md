Read, compare and propose
=========================

Use the current [API](../../api.md) and [record types](../../../static/records.d.ts). Discover names via `describe` in chat or `session.describe()` in a browser or Bun. Substitute real keys from queries for examples. Preserve every returned `ref`, including department and program on group references. A missing result, an unavailable projection and an empty choice set have different meanings.


Follow one listing
------------------

For MCP, call `batch` with this argument, replacing the example code. The named arrays are in `rows[0]`. Keep relevant entries from `receipts`. An inclusion puts related rows in an array on the returned row. A traversal changes which rows you get.

    {
      "queries": {
        "listings": {"from":{"kind":"section","key":"CS 1400-01"},"steps":[],"select":["code","unscheduled","primary_section"],"include":{"instructors":["name"]}},
        "meetings": {"from":{"kind":"section","key":"CS 1400-01"},"steps":[{"via":"memberships"},{"via":"physical"}],"select":["code","slots","slot_tags","rooms","room_tags"],"include":{"prepared":["listings","faculty","slots","rooms","requires_room"],"effectiveAssignment":["slot","room"]}}
      }
    }

Follow an alias's `primary_section` with a new query. Check every physical meeting. For each, compare the original selectors, prepared choices and effective placement. Follow `memberships` back to `listing` for shared participants. Check `assignment` and `diagnostic` when a stored destination disappears from the grid. A page receipt covers the full selection. A count receipt detects only count changes. Use narrow projections that still include everything the decision depends on.

For a browser or Bun session, import `from`, `workflows` and `timetable` from the public module. In the interactive preload use `const {from, workflows, timetable} = marmot`. For a reactive grid use the following with your own render and error handlers.

    const scope = workflows.department("Computing")
    const queries = timetable(scope)
    const stop = session.live.watchBatch(queries, event => {
        if (event.status !== "ready") return report(event.reason)
        const {listings, memberships, meetings, domains} = event.snapshot.rows[0]
        render(listings, memberships, meetings, domains)
    })

Call `stop()` on teardown. Use `session.draft` for the same prospective view. The batch follows actual membership links. Also resolve aliases whose primary lies outside the selection.


Choose the right scope
----------------------

*   **Department.** `workflows.department(name).via("instructors")` includes instructors from other departments. Compare with `from("department", name).via("faculty")` for affiliation.
*   **Faculty.** Compare `workflows.faculty(name)` for teaching with `from("faculty", name).via("attends")` for commitments and `via("preferenceMeetings")` from faculty for scoring. Check workload, availability and authored preferences separately. Compare `effective_preferences` with the original list by faculty key.
*   **Advisor.** Use `workflows.program(name).prefix("code","SD ")` for one subject. Check `session.live.explain(programRef,"sections",sectionRef)` or MCP `read` with `request` containing `op:"explain"`, `from`, `via` and `to`. Check the supporting student and conflict groups. Disabled groups also count for discovery. Check [pair records](#check-all-conflict-pairs) for active criteria and `meeting.violations` for current penalties.
*   **Facilities.** Inspect `room.departments` for raw allocations and traverse `allocatedTo` for the effective set. Inspect `prepared_meeting.eligibleRooms` and `eligibleSlots` for choices. Check SpecifyRoom, allocation overrides, placement and displacement authority separately.

Finish builder selections with `select()`, `select(...fields)`, `selectAll()` or `count()`. For MCP use the corresponding JSON in [Read and observe](../../api.md#read-and-observe). For large answers call `page` with a small limit, reuse the same query with the returned `next` as `cursor`, and restart on a stale cursor.


Check all conflict pairs
------------------------

Follow `meeting.conflicts` to find direct physical pairs and grouped conflicts. Include `meetings` to see all participants, including the starting meeting. A rule can exist even if the current schedule satisfies it. Use the returned physical meeting key for `key`.

    const rules = from("meeting", key).via("conflicts")
        .select("priority", "first", "second", "first_meetings", "second_meetings")
        .include("meetings", "code")
    const affected = session.live.query(rules).rows

For MCP use `page` with the following arguments, replacing the example meeting key.

    {"query":{"from":{"kind":"meeting","key":"BIOL 1010-01.1"},"steps":[{"via":"conflicts"}],"select":["priority","first","second","first_meetings","second_meetings"],"include":{"meetings":["code"]}},"limit":25}

For a direct pair, `first` and `second` are the two meeting keys. For a group, the arrays identify which meetings are on each side. A meeting on the same side as the starting meeting is another participant in the rule. Only cross-side overlaps trigger the grouped penalty. Keep one row per rule when counting conflicts.


Preview a concrete change
-------------------------

Suppose an advisor wants to change an existing student group's soft priority. First query the exact group including priority, requirements and enabled state. Ask where it ranks relative to competing needs. Use its full returned reference and retain the read receipt. For MCP `simulate`, replace the example account, group, number and receipt object with real values. Include additional receipts for any other assumptions.

    {
      "principal": {"account":"ACCOUNT"},
      "description": "Raise the priority of avoiding first-year course overlaps",
      "preconditions": [{"request":{"op":"query","query":{"from":{"kind":"student_group","department":"DEPT","program":"PROGRAM","key":"GROUP"},"steps":[]}},"view":"live","checksum":"COPY THE ACTUAL RECEIPT"}],
      "changes": [{"action":"edit","ref":{"kind":"student_group","department":"DEPT","program":"PROGRAM","key":"GROUP"},"fields":{"priority":2}}],
      "queries": {"after":{"from":{"kind":"student_group","department":"DEPT","program":"PROGRAM","key":"GROUP"},"steps":[],"select":["priority","requirements","enabled"]}}
    }

If there is no suitable student group, check the program's `students` and `conflicts` first. Retain a receipt for the absence of the proposed key. Creating a group requires separate authority. Use the exact department, program and a new name in the ref, `action:"add"` and fields like these, substituting verified course codes and an agreed priority.

    {"description":"First-year path","priority":3,"enabled":true,"requirements":[{"courses":["A"]},{"courses":["B","C"]}]}

The same simulation request goes to `session.proposals.simulate`. Compare `results.after` and relevant effective pairs or violations with the original. An accepted priority change can leave the placement unchanged. For a list edit include the full desired list. Use the [preference inputs](../../api.md#faculty-preference-inputs) for ranked wishes.

For a move, inspect MCP `read` with `{"request":{"op":"destinations","meeting":"OWNER-01.1"}}` using the actual physical key. Choose a trial and review displaced meetings, broken matches and score deltas. Use `placements` in simulation. Supply the physical key as `section`, keep the slot for a room-only move, and include explicit reassignments or `slot:null` for every agreed displacement.

Check every validation, decision, projection error and query result before offering handoff. If assumptions changed, re-read and revise. Pass the complete proposal through unchanged following the [chat](../../marmot-mcp/SKILL.md) or [local](../../marmot-local/SKILL.md) path. The [receiving UI](ui.md#review-an-incoming-proposal) makes the final review possible.
