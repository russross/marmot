---
name: marmot
description: Query, observe and edit a Marmot university timetable from browser and local agent adapters.
---

Marmot
======

Use the [guide](../index.md), [API](../api.md) and [declarations](../../static/marmot.d.ts). Check the [release](../release.json) for the current session. Connect to https://marmot.russross.com for shared work. Run test writes only on disposable instances.

1.  Discover kinds, edges and actions with session.describe(). Select keys and relevant fields. Preserve returned refs. Use live for published data and draft for proposals.
2.  Traverse named relationships. Keep affiliation, instruction, attendance, placement and curriculum interest distinct. Use explain for curriculum membership. Subscribe to the query for concurrent updates.
3.  Check individual permissions, stage a concrete batch, and inspect the complete review. Show affected identities, conflicts and score effects. Commit only authorized changes using the retained review. Keep passwords out of reports.
4.  For placement or policy workflows use the dedicated operations in the API. Keep solver coverage visible. Never infer permission from read access. Retry an uncertain commit with its original handle.

Read the [workflow examples](references/workflows.md) for common selections.

For an MCP session, start with describe. Use batch for consistent named results and page to bound large queries. Watch and watchBatch return handles for poll and unwatch. Use placement to review a candidate, adopt to stage it and review to obtain a separate publishing handle. Keep policy and scheduling operations separate. Query the current authorization record to verify dynamic program scope and the separate roster, priority and requirements permissions.
