Scheduling workflows
====================

A workflow composes [queries](queries.md) and concrete [transactions](transactions.md). Adapters choose display, scope and confirmation. Neither UI labels nor a global department selection determine traversal or authority.

*   Department scheduling starts with owned listings, then follows memberships to physical meetings and prepared domains. Include assigned faculty across departments.
*   Faculty scheduling starts with teaching assignments. Use attendance for effective time commitments. Workload follows each registration’s own teaching roster and allocations.
*   Program scheduling begins with structural listing membership. Filter on the exact subject token plus a space for a code prefix selection. Following an instructor's listings directly to programs excludes unrelated sibling listings. Following the course first can include those programs.
*   Editing a roster changes the listing. Cross-department teaching affects workload without transferring the professor's affiliation. Room choices require the independent room permissions. Use complete review for shared effects.
*   Resolve solver selections to numbered physical keys. An explicit empty set must never become an unrestricted run. Keep observing a run separate from adopting a candidate.

Named selections
----------------

Expose department, faculty, program and teachingNeighborhood selections through the catalog. Expand timetable into a batch over listings, memberships, physical meetings, effective assignments and domains. Keep adapter handles local. Resolve bulk write targets before review and never reselect during commit.


Browser upgrades
----------------

On a confirmed [client release mismatch](api.md#dependent-logins-and-releases), prompt the user to reload at startup or during use. Stop automatic retries, mark displayed data stale and suspend new writes. Preserve unsaved work for inspection until the user confirms its loss. A transient connection failure alone does not require a reload.

Keep the session open while a save is pending. For an unknown outcome retain the original review and follow [exact retry rules](transactions.md#public-client-drafts). If a release mismatch prevents retry, ask an administrator to verify the original outcome before reloading. Never recreate the write in a fresh session as a recovery step.


Receiving proposals
-------------------

Offer an opt-in switch to listen for proposals addressed to the signed-in account. Indicate when listening and when a proposal arrives. Allow dismissal and stopping delivery. Treat sender descriptions and assumed identities as unverified. Show the actual proposed edits and their effects. Never replace an existing draft silently.

Follow [proposal validation](transactions.md#proposal-transfer). The recommended UI automatically rejects proposals with failed or unavailable exploration checks and asks the user to have their agent recheck the current data and revise the proposal. The agent has the context for interpreting its original assumptions. Avoid asking the recipient to interpret unfamiliar checks or override them during a conflict.

Successful validation leaves the changes in an ordinary editable draft. Require the user's explicit approval to save. All other sessions observe publication through normal synchronization.
