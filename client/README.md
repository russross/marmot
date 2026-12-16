Marmot terminal client
======================

Build and run
-------------

1.  Install Bun, the Rust `wasm32-unknown-unknown` target, `protoc`, and `wasm-bindgen-cli` 0.2.129. The CLI version must match `client/wasm/Cargo.toml`.
2.  From the repository root, run `bun install --cwd client --frozen-lockfile` and `make -C client wasm`.
3.  Start a scheduling server and seed a fresh term if needed. See [Term server](../spec/server.md).
4.  Run `bun run client/repl.ts https://marmot.russross.com`. Run `make -C client check` to type-check and exercise synchronization against a disposable server.

The JSON terminal and browser use the same public entry point. The interactive command interpreter uses the internal session engine. Bun reads the generated module locally. For browser deployment, run `make -C client browser` and publish `client/generated/browser/marmot.js` and `marmot_browser_bg.wasm` together. Serve the WASM with `Content-Type: application/wasm`. Use a same-origin URL that forwards gRPC-Web POSTs to the server and streams response bodies without buffering. A cross-origin deployment needs its own CORS configuration. The server URL may include a proxy prefix, which must be stripped before the request reaches the gRPC service.


Terminal workflow
-----------------

Set `MARMOT_ACCOUNT` and `MARMOT_PASSWORD_FILE` to sign in. Set `MARMOT_ACTING_ROLE=college-admin` to exercise college administrator authority. Use `whoami` to check the account, role and connection. Without credentials the session is anonymous.

The REPL prints the loaded term, record counts, root, and placement state, then follows server changes. An update reports added, removed, and changed leaf records observed between verified states. A burst of updates may appear as one comparison. Connection loss leaves the most recent verified data available while the client reconnects.

    show faculty ross
    show courses cs 2810
    show sections "cs 2810"
    show meetings "cs 2810"
    lints "cs 2810"
    watch show placements "cs 2810"
    unwatch
    scopes program computing
    scope department Computing
    show conflicts
    scope college

Use `watch show KIND`, `watch lints` or `watch workers` to follow one live view. Starting another view replaces the previous watch. `unwatch` stops it.

Type `help` for the complete list of commands. Terms match case-insensitive substrings of the top-level row's one-line summary. All terms must match, and double quotes preserve a phrase as one term. Each result includes its details and groups of direct relationships. Related objects contribute one-line summaries only. For example, `show faculty ross` includes Ross's availability, ranked preferences, and sections. A course view that links to Ross shows only the faculty summary.


Editing inputs in the REPL
--------------------------

Open a transaction with `begin` or make the first edit directly. The prompt changes to `marmot*>`. Use `review` to inspect the proposed changes, stale values, authorization and score impact. Only `commit` saves changes. Use `rollback` to discard them. Finish the transaction before quitting, logging out or switching scopes. A script that ends with a transaction open exits unsuccessfully without submitting it.

Type `help`, `help edit`, `help section`, or `edit section -h`. Use `input TYPE KEY` for the current editable value and `show` for the synchronized inspection. Quote keys and field values with spaces. List fields replace the entire list. Separate items with commas or repeat the field. Set an optional value or a list to `-` to clear it.

    edit course "CS 2810" title="Computer Organization and Architecture"
    edit section "CS 2810-01" faculty="Russ Ross"
    edit meeting "CS 2810-01.1" room_tags=lecture
    edit availability "Russ Ross" windows=MWF@09:00-12:00,TR@13:00-16:00
    review
    rollback availability "Russ Ross"
    commit

Use `add`, `edit`, `delete`, and `rename` for the supported input types. Conflict groups and student groups both use `DEPARTMENT PROGRAM NAME`. Use `show studentgroups` for inspection. For example, `add student_group Computing "Software Engineering" Juniors priority=4 requirements="CS 4307|IT 2300,CS 2810"` requires either database class and CS 2810. Priority must be 1–9. Use `departments="Computing,Math"` on a room for equal access or `departments=-` to open it to every department. Preference requests are supplied as repeated `requests=` fields in rank order. For example, `requests=day-off requests="avoid-slot|M0900"`. Use `help preferences` for every request form. A rename uses a server cascade where that type supports it. Conflict groups, student groups, availability, preference lists, and anti-conflicts have owner-derived or composite keys and no direct rename command.

Use `show faculty` for workload totals and itemized contributions. Replace releases with repeated fields such as `edit faculty "Ada Example" releases="3|Program director" releases="1.5|Grant"`. Use `releases=-` to clear the list.

A rejected commit retains the draft for correction. If the outcome is unknown, retry `commit` with the same draft. `commit refresh` replaces stale before-values for the entire draft. Add `TYPE KEY` to refresh one entry. Refresh reports the values it replaced and preserves the proposed after-value. A plain `commit` always submits the captured before-values. `rollback TYPE KEY` withdraws the edit entirely. An accepted commit is followed by the same synchronized input and prepared-data reports as edits from another client.

Typed reports
-------------

Use `timetable` for the published view, `projections` for draft-aware timetable, workload and lint reports, `score` for term-wide penalties and `destinations "CS 2810-01.1"` for individual move trials. These are read-only. Use `submissions` for current closures and department history. A department transition accepts a note, for example `policy close Computing "Ready for review"`, followed by review and commit.


Meetings and placement
----------------------

Use `offer` to create a registration, membership and first meeting. Put meeting fields after `--`. Use `meet` for an additional physical meeting. Use `add section` for the registration alone when attaching it to an existing meeting with `share`.

    offer "CS 2810-02" course="CS 2810" department=Computing -- slots=M0900
    si "CS 2810-02.2" slots=T1000
    review
    rollback

See `help share`, `help concurrent` and `help contained` for the other presets. Review the full affected lists before committing. Use `input section_meeting` with a local numbered key to inspect participation and `input meeting` with the physical key for time, room and attendance effects.

Use `move` to include required displacements or `place` for exact edits. Separate simultaneous edits with `--`. A dash in the slot position unplaces a meeting. Accepted proposals enter the scheduling transaction. Use `refresh placements` for stale assignments and repeat `review` before saving.

    move "CS 2810-01.1" M0900 "Room A"
    review
    rollback
    place "CS 2810-01.1" - -- "CS 2810-02.1" M0900 "Room A"
    review
    commit


Solving
-------

    workers
    solve workstation live sat 60 1024 -- "CS 2810-01.1"
    follow RUN_ID

Use the returned run ID. Limits are seconds and MiB. Omit the meeting list to use the authorized scope. Choose `draft` to include pending changes. `place --for-solve` permits intermediate placement review with deferred score checks. See `help solve` for engine options.

Ctrl-C during `follow` returns to the prompt and leaves the worker running. Use `cancel RUN_ID` to stop it, then `follow RUN_ID` for the final status. A candidate can enter the draft automatically when the original snapshot and draft still match. Check `staged`, then use `review` and `commit` or `rollback`.


Administration
--------------

Policy batches and individual password changes each use a separate transaction. Finish any scheduling edits first. Use `help policy` for all operations and scopes. Separate policy changes with `--`. The server previews the whole batch. `review` shows the captured result again.

    allows Grant term
    policy protect 10 placement-only
    review
    rollback

Use `password set ACCOUNT FILE` to stage a password read from a private file, or `password clear ACCOUNT` to stage disabling sign-in. Review identifies only the operation and account. Use `commit` or `rollback`. Use `logout` to revoke the current sign-in and quit.

See the [client session API](../spec/api.md) for inspection, editing and draft semantics.

See [deployment and UI integration](../deploy/README.md) for the shared development server and published TypeScript declarations.


JSON adapter
------------

Run `bun run client/repl.ts --json SERVER_URL`. Keep stdin open across requests. Each line is one JSON object with a unique string id. Replies carry id and result or error. Watch updates carry watch (the creating request id) and event. The initial event precedes the acknowledgment.

    {"id":"1","op":"describe"}
    {"id":"2","op":"watch","query":{"from":{"kind":"section"},"steps":[{"prefix":{"field":"code","value":"SD "}}],"select":["code"]}}
    {"id":"3","op":"unwatch","handle":"2"}

Use query, watch or explain with optional draft true. Check accepts requests. Stage accepts changes. Review returns a handle and the current draft evaluation. Commit and discard require that handle. Refresh acknowledges new before-values. Policy takes a separate batch of changes and returns its own review handle. Use state and score for inspection. Closing stdin never commits. An unresolved transaction produces a nonzero exit.


MCP over stdio
--------------

Use `bun run client/repl.ts --mcp SERVER_URL` with the same credential environment. The server advertises its tools through tools/list. Each tool accepts the JSON adapter fields without id or op. Use watch or watchBatch then poll with the returned handle. Poll returns the latest event or an unchanged marker. Use unwatch to release it. Standard output carries JSON-RPC only.

Both adapters support batch and page, destinations, placement and adopt, workers, solve, status and cancel. Use placement with explicit edits and optional initialize, then adopt using the returned handle. Review and commit are separate. Solve accepts a request object. Use status and cancel with the run identifier.
