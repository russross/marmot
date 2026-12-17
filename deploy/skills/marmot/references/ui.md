From the CSET mockup to a working UI
====================================

The December 14 mockup shows a College Dashboard, Department Objectives and an Interactive Scheduler. Use the same decisions even if the screens change. Start with one department's live timetable, follow one listing into its details, then preview one change through review. This tests identity, scope and concurrent updates before building more editors. For new controls, use the [specification index](../../index.md#look-up-a-rule) to check the model first.


Prompt for a reload
-------------------

When Marmot requires a newer client, show one persistent notice such as **“Marmot has been updated. Reload to continue.”** Provide a **Reload Marmot** button. Wait for the user to choose it. Stop retries and disable new edits and saves. If a timetable is visible, label it as the last synchronized view.

Handle both entry points with the same notice.

*   **At startup**, compare the live release manifest with the module's `release`. Also catch rejection from `connect()` because the server can change between the check and the first request. No session exists yet if connection fails. A failed manifest fetch alone is a connection problem.
*   **While connected**, check `session.connection.phase` and use `session.subscribe` to observe connection events. Show the notice when `event.type === "connection"` and `event.state.phase === "upgrade-required"`. Handle an upgrade error from an individual request too. See [release detection](../../api.md#dependent-logins-and-releases). Let ordinary reconnects recover without a reload prompt.

Before reloading, show any unsaved form text and draft changes so the user can copy them. Explain that reloading loses local edits and require confirmation before discarding them. If a save is in progress, wait for its result. For an unknown outcome, keep the session and original review available for [recovery](../../workflows.md#browser-upgrades) and withhold Reload until resolved.

On confirmation, reload the page to fetch matching JavaScript and WASM and reconnect. Test an outdated initial load, an upgrade with unsaved edits, an uncertain save and a temporary network outage.


Choose what to show
-------------------

Keep the ordinary interaction short when one control maps to one decision and the hidden detail can round-trip intact. Expand it when identity, authority, alternatives or the consequences differ. If an editor cannot preserve a value, show the current value read-only and explain the gap. Never rebuild a record from just its visible fields.

*   **One card** works for one ordinary meeting. Draw its weekly pattern on each meeting day. A drag changes the entire pattern. Use the numbered physical key for selection and count that meeting once. Show listing names on the card and unfold participants, room use and attendance on demand.
*   **Split or shared** needs a component picker or separate cards. Moving a shared lab moves it for everyone. Traverse back to all memberships even outside the filter. Distinguish the listing's local number from the owner's physical key. Resolve whole-section aliases through `primary_section`. Show the primary's placements without making a second booking.
*   **Online** can be a visual lane for synchronous roomless classes. Keep their slot and null room. Separate unscheduled offerings, unplaced meetings, an absent timetable and a room shown without reservation. Display A/B term halves. Opposite halves can share space and time.
*   **Ownership colors** can help navigation. A department filter, a faculty affiliation and a program's interest answer different questions. Use actual permissions on the intended action. Include out-of-view effects in review.

Use the [query recipes](workflows.md) to connect these views. Read the connected account and acting role from the session. When switching accounts, resolve pending work, stop old subscriptions and open a fresh session. Distinguish closing a view from signing out with `logout()`. Keep display filters, expanded cards, step progress and pending form text local. Subscribe to live data and keep the draft visible across screens. When a watched row changes during editing, show both versions before reconciling. Never reset a form just because the root changed.


Department Objectives
---------------------

These steps edit the same data as the timetable. The chair chooses the teaching roster. Solving chooses placements. Give each step a useful preview before users move on.

1.  **Faculty.** Show participation, workload range, releases and teaching across departments. Include unknown contributions and unscheduled teaching. A team shares one primary listing's workload equally. Show the full roster even in a single-instructor editor. Distinguish “teaches,” “attends” and “counts toward preferences.” Separate hard availability from ranked wishes. Use the [coaching prompts](coaching.md) beside the controls.
2.  **Courses.** Separate catalog defaults, requested sections, potential faculty, actual registrations and each meeting's options. Preserve undecided, zero and inherited values. Let a chair apply choices to a visible list of sections, expand it to exact changes, and preview exceptions. Keep the curriculum count override separate. Show a cross-list as an alias only when the entire offering is shared. Ask what “All sections same day” or simultaneous teaching means before enabling it.
3.  **Groups.** Start with a program and show “take all of these” with nested “choose one” alternatives and a ranked soft priority. Explain which pairs actually receive pressure and why. Show [direct and grouped conflicts](workflows.md#check-all-conflict-pairs) separately from current violations. Keep existing advanced groups, reductions and includes visible. Never promise conflict-free enrollment or use headcount as a weight.
4.  **Submit.** Keep progress checks separate from saving. Show unsaved work, lints and unresolved decisions. After saving, preview the separate department closure using `session.policy.review` with a `closure` change. Require confirmation before policy commit. Read current closures from `authorization` and past events from `submission_history`. Reopening needs separate authority. Show how to request it when unavailable. An independent restriction can still apply.


Replace mock data deliberately
------------------------------

*   **Bell Schedule.** A block picker can present slot tags and expand their concrete members. An interval fitting inside a drawn block does not establish eligibility. Preserve explicit slots and tags. On creation omitting both time fields allows a default where available. Empty arrays suppress it. Show the number of usable times after availability filtering, including zero. Editing a shared tag affects every consumer.
*   **Rooms.** Separate department allocation, options for this meeting, occupancy and authority to move here. Empty department allocation opens a room to all. Empty room choices on a meeting requiring space leave no destination. Offer multiple suitable rooms. A floor plan and its geometry need a separate design. Avoid implying the API stores them.
*   **Preferences Library.** Use plain-language templates over [supported requests](../../api.md#faculty-preference-inputs). Preview an example and show effective versus inactive requests. Reorder the complete authored list. A template edit should never silently rewrite everyone who used it. Surface unrepresentable preferences to the team.
*   **Dashboard.** Show the connected term. A semester switcher or copying a prior semester requires another source. Label historical enrollment with its term. Avoid reporting it as current seats filled. Define denominators, counting units, exclusions and any rounding in utilization reports. Separate informational lints, invalid data, unplaced meetings and scored violations.


Try a move and save
-------------------

1.  Use effective assignments to draw the grid. For “Need a time,” check placement presence, unplaced keys and diagnostics. Keep stored assignments for repair. Use `draft.destinations(key)` for trials. Empty-looking cells can be blocked by constraints outside the view.
2.  For a room-only move preserve the slot. Use `draft.reviewMove(edit)` and inspect its expanded edits, including displaced meetings. For several explicit assignments use `reviewPlacement`. Show conflicts, broken matches and the first changed score priority with affected people. Stage only the exact accepted placement review with `stagePlacement`. Keep previews keyboard accessible without dragging.
3.  For solver suggestions show source, movable meetings and fixed absences before starting. Keep an empty selection empty. Show stopping reason, coverage and proof status separately. A returned candidate requires explicit placement review and staging. See [solver results](../../solver.md).
4.  Compare live and draft, including input changes that unplace meetings. Show the whole `draft.review()` and gate Save on acceptance and user confirmation. Re-review after a change. For an uncertain outcome keep the session and retry only the original review. For stale values show the competing edits before refreshing.


Verify live updates
-------------------

1.  Open two independent sessions on the live site. Use real scheduling changes already authorized for publication. If no such change is ready, verify the read and reconnect behavior and defer the publication check until the next authorized save. In session B, leave a view open that displays the value scheduled to change in session A.
2.  Save a change to that value in session A. Verify that session B shows the committed value automatically without a reload.
3.  Disconnect session B while leaving its view open. Verify that it shows the last verified data and a reconnecting indicator. While B is offline, save another authorized scheduling change in A that affects the open view. Restore B’s connection and verify that it shows the latest committed value and clears the indicator without a reload.


Review an incoming proposal
---------------------------

Offer an opt-in **Receive proposals** control for a signed-in user. Show the exact receiving account and a clear listening status. Provide Stop, Dismiss, Review and a separate Save. Use the [proposal API](../../api.md#proposals).

*   Iterate `session.proposals.subscribe(controller.signal)`. Wait for `listening`. Abort on stop, sign-out or account change. Clear the indicator on failure or stream end. Multiple listeners may receive the same proposal. There is no durable inbox.
*   Treat descriptions and sender identities as unverified text. Inspect under the receiving account, reject malformed payloads and failed or unavailable preconditions, and ask the agent to recheck. Show the actual changes and flag changed effects. Leave the precondition override out of the standard UI.
*   Preserve an existing draft. Let the user resolve it before adopting. After the user chooses to bring the proposal into the draft, call `adopt`, check `staged` and recheck effects. Adoption creates an editable draft. Use the same review, discard and explicit Save path as manual editing.

For local agents, offer a separate [limited token workflow](token.md) showing the selected actions, resources, expiration and revoke control. Receiving a proposal requires no token for the sender.
