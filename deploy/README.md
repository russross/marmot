Marmot UI integration
=====================

Start with a read-only view of the live timetable. The service at `https://marmot.russross.com` hosts one term. Use its public browser library for every read, edit, permission check and calculation. All users share this database. A committed experiment changes other people's schedules.

For a client project's agent instructions, retain only this pointer to Marmot guidance.

> For Marmot work, fetch https://marmot.russross.com/llm/marmot/SKILL.md afresh at the start of each task. Follow its links as needed. Never install, mirror or commit copies of the skill or its references. Record the integrated release identifier in this project.

Read the [live skill](marmot/SKILL.md), [current release](release.json), [client changes](changes.md), [API reference](api.md) and [TypeScript declarations](../static/marmot.d.ts). The skill includes an [integration checklist for the CSET screens](marmot/references/integration.md). No server login shell, database access, Marmot checkout or private documentation is needed.


First live view
---------------

Serve the UI from a trusted web origin. Use a module script. This complete example works anonymously and makes no edits.

    <!doctype html>
    <meta charset="utf-8">
    <title>Marmot timetable</title>
    <p id="status">Connecting…</p>
    <ul id="classes"></ul>
    <script type="module">
      import { connect, release } from "https://marmot.russross.com/static/marmot.js";
      const endpoint = "https://marmot.russross.com";
      const status = document.querySelector("#status");
      const list = document.querySelector("#classes");
      try {
        const session = await connect(endpoint);
        function render({ sections, meetings }) {
          const titles = new Map(sections.map(r => [r.section.code, r.title]));
          list.replaceChildren(...meetings.map(({ meeting, domain, placement }) => {
            const li = document.createElement("li");
            const when = placement ? placement.slot.name : "Unplaced";
            const where = placement ? placement.room?.name ?? "Roomless" : "";
            li.textContent = [meeting.code, titles.get(domain.owner), when, where,
              domain.faculty.join(", ")].filter(Boolean).join(" · ");
            return li;
          }));
        }
        const stop = session.watchTimetable(render);
        const update = () => {
          status.textContent = [session.calendar()?.name, release, session.connection.phase].join(" · ");
        };
        update();
        const off = session.subscribe(update);
        window.addEventListener("pagehide", () => { stop(); off(); session.close(); }, { once: true });
      } catch (error) {
        status.textContent = String(error);
      }
    </script>

The [module](../static/marmot.js) loads [WASM](../static/marmot_browser_bg.wasm) beside it. Prefer importing directly. If bundling, keep the JS, WASM and adjacent declaration files from one release together. Allow the server origin for scripts and connections and enable WASM compilation in the UI's content security policy. Use [connection troubleshooting](marmot/references/sessions.md) if startup fails.


Integration sequence
--------------------

1.  **Session and accounts.** Own one session in the application. Call `connect(endpoint, { remember: localStorage })` at startup on a trusted device. If `session.account` is null, offer sign-in or read-only browsing. Close that session when replacing it. Use `connect(endpoint, { credentials: { account, password, actingRole: "college-admin" } })` for a dedicated administrator login. Omit the role for faculty. Include `remember` only when requested. Never put a credential in source, an agent prompt or an issue. See [sessions](marmot/references/sessions.md).
2.  **Replace mock catalogs.** Use `watchInputs("course", render)` and the other singular input kinds. Retain each row's typed `ref` for edits. Choose the view with `scopes()` and `selectScope()`. Subscribe once per mounted view and unsubscribe on teardown. Keep presentation filters local.
3.  **Render the timetable.** Use `watchTimetable`. Index by physical meeting code and registration code separately. Display unscheduled offerings in a list, unplaced meetings in a placement queue, and each active meeting once per weekday. See [meetings](marmot/references/meetings.md).
4.  **Build one editor.** Start with a section's seat or waitlist capacity. Open `begin()` before staging anything. Read the input, patch one field, show `reviewDraft()`, and exercise Cancel with `rollback()`. Test Save only on an intended change. Handle stale edits and uncertain outcomes before reusing the form pattern. See [transactions](marmot/references/transactions.md).
5.  **Connect Department Objectives.** Use real listing edits and optional planning fields. Show `workloads()` and `watchLints`. Use `draftReports()` to preview the effects of a valid draft across the timetable, workload and lints. Let the chair confirm the roster. Show student groups and conflict groups separately under each program. See [planning](marmot/references/planning.md) and [curriculum](marmot/references/curriculum.md).
6.  **Add faculty controls.** Start with availability, ordered preferences and releases. Display every team member. A read-only team roster with REPL editing is acceptable until the editor can preserve the complete team. See [faculty](marmot/references/faculty.md).
7.  **Enable moves.** Request `destinations(code)` on selection. On drop, review the chosen move, show displaced meetings and the complete decision, stage an accepted review, then use the ordinary Save flow. See [placement and scores](marmot/references/placement.md).
8.  **Add solving.** Choose an available worker, follow the run and review its candidate. Show partial coverage and omitted meetings explicitly. A completed solve never substitutes for Save. See [solving](marmot/references/solving.md).
9.  **Add submission and reopening.** Show `policy()` and `submissionHistory()`. Use [authorization](marmot/references/authorization.md) to check available actions. Save input changes before submitting the separate closure transaction.

When a gesture cannot be represented accurately, keep that action unavailable and show the stored values. Send the maintainer the gesture, an anonymized example, API calls attempted, observed decision and desired result. Record the release. Avoid a second scheduling model or durable client-side database.
