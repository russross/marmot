Scheduling workflows
====================

A workflow composes [queries](queries.md) and concrete [transactions](transactions.md). Adapters choose display, scope and confirmation. Neither UI labels nor a global department selection determine traversal or authority.

*   Department scheduling starts with owned listings, then follows memberships to physical meetings and prepared domains. Include assigned faculty across departments.
*   Faculty scheduling starts with teaching assignments. Use attendance for effective time commitments. Workload follows the primary teaching roster.
*   Program scheduling begins with structural listing membership. Filter on the exact subject token plus a space for a code prefix selection. Following an instructor's listings directly to programs excludes unrelated sibling listings. Following the course first can include those programs.
*   Editing a roster changes the listing. Cross-department teaching affects workload without transferring the professor's affiliation. Room choices require the independent room permissions. Use complete review for shared effects.
*   Resolve solver selections to numbered physical keys. An explicit empty set must never become an unrestricted run. Keep observing a run separate from adopting a candidate.

Named selections
----------------

Expose department, faculty, program and teachingNeighborhood selections through the catalog. Expand timetable into a batch over listings, memberships, physical meetings, effective assignments and domains. Keep adapter handles local. Resolve bulk write targets before review and never reselect during commit.


Local agent protocol
--------------------

The [JSON line adapter](../client/README.md#json-adapter) uses one public session per process. Correlate replies by request id and notifications by watch id. Preserve opaque review handles locally. Stage and refresh invalidate a previous scheduling review. Keep policy review separate from the scheduling draft. Require the retained handle to submit or withdraw a reviewed batch. An unknown scheduling outcome allows only retry of the matching handle. Closing input never submits a batch. Exit unsuccessfully with unresolved changes.

The stdio MCP adapter exposes the same operations through tools/list and tools/call. Keep stdout for JSON-RPC messages. Deliver the latest watch state by handle through poll. Coalesce changes between polls. Solver observation and cancellation are independent. A placement proposal has a separate handle for adoption into the local draft. Only an accepted whole-draft review can publish.
