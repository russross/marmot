Marmot release
==============

2026-12-17.1
------------

`meeting.conflicts` and `section_conflict.meetings` now include direct physical pairs in both directions. Grouped conflicts retain their existing participants. Queries, watches, counts and read receipts using these relationships can change. Signatures, stored records, scoring and placement are unchanged.

Reload the browser or fetch fresh JS and WASM together for Bun. Reconnect hosted tools. Re-run affected queries and review proposals with changed preconditions. Remove any workaround that separately appends direct pairs to traversal results. Clients using the standard [conflict query](marmot/references/workflows.md#check-all-conflict-pairs) need no code changes.


2026-12-16.3
------------

[Scheduling client](api.md) with semantic queries, read receipts, ordinary draft transfer, account-directed proposal delivery and dependent sessions. Browser, local Bun and hosted MCP access share this release. Storage version 3 and authorization schema 8.
