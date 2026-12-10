Marmot inspection client
========================

Build and run
-------------

1.  Install Bun, the Rust `wasm32-unknown-unknown` target, `protoc`, and `wasm-bindgen-cli` 0.2.129. The CLI version must match `client/wasm/Cargo.toml`.
2.  From the repository root, run `bun install --cwd client --frozen-lockfile` and `make -C client wasm`.
3.  Start a scheduling server and seed a fresh term if needed. See [Term server](../spec/server.md).
4.  Run `bun run client/repl.ts https://marmot.russross.com`. Run `make -C client check` to type-check and exercise synchronization against a disposable server.

The terminal and browser use the same entry point and WebAssembly module. Bun reads the generated module locally. For browser deployment, run `make -C client browser` and publish `client/generated/browser/marmot.js` and `marmot_browser_bg.wasm` together. Serve the WASM with `Content-Type: application/wasm`. Use a same-origin URL that forwards gRPC-Web POSTs to the server and streams response bodies without buffering. A cross-origin deployment needs its own CORS configuration. The server URL may include a proxy prefix, which must be stripped before the request reaches the gRPC service.


Terminal workflow
-----------------

The REPL prints the loaded term, record counts, root, and placement state, then follows server changes. An update reports added, removed, and changed leaf records observed between verified states. A burst of updates may appear as one comparison. Connection loss leaves the most recent verified data available while the client reconnects.

    show faculty ross
    show courses cs 2810
    show sections "cs 2810"
    scopes program computing
    scope department Computing
    show conflicts
    scope college

Type `help` for the complete list of commands. Terms match case-insensitive substrings of the top-level row's one-line summary. All terms must match, and double quotes preserve a phrase as one term. Each result includes its details and groups of direct relationships. Related objects contribute one-line summaries only. For example, `show faculty ross` includes Ross's availability, ranked preferences, and sections. A course view that links to Ross shows only the faculty summary.


Editing inputs in the REPL
--------------------------

Type `help`, `help edit`, `help section`, or `edit section -h`. Use `input TYPE KEY` for the current editable value and `show` for the synchronized inspection. Quote keys and field values with spaces. List fields replace the entire list. Separate items with commas or repeat the field. Set an optional value or a list to `-` to clear it.

    edit course "CS 2810" title="Computer Organization and Architecture"
    begin
    edit section "CS 2810-01" faculty="Russ Ross" room_tags=lecture
    edit availability "Russ Ross" windows=MWF@09:00-12:00,TR@13:00-16:00
    commit preview
    rollback availability "Russ Ross"
    commit

Use `add`, `edit`, `delete`, and `rename` for the supported input types. A conflict group's key is `DEPARTMENT PROGRAM NAME`. Preference requests are supplied as repeated `requests=` fields in rank order. For example, `requests=day-off requests="avoid-slot|M0900"`. Use `help preferences` for every request form. A rename uses a server cascade where that type supports it. Conflict groups, availability, preference lists, and anti-conflicts have owner-derived or composite keys and no direct rename command.

Each edit outside a batch attempts a save immediately. In a batch, `commit preview` marks stale entries and shows the proposed changes. `commit refresh` replaces stale before-values for the entire draft. Add `TYPE KEY` to refresh one entry. Refresh reports the values it replaced and preserves the proposed after-value. A plain `commit` always submits the captured before-values. `rollback TYPE KEY` withdraws the edit entirely. An accepted commit is followed by the same synchronized input and prepared-data reports as edits from another client.

See the [client session API](../spec/api.md) for inspection, editing and draft semantics.

See [deployment and UI integration](../deploy/README.md) for the shared development server and published TypeScript declarations.
