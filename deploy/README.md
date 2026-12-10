Marmot deployment and UI integration
====================================

Browser integration
-------------------

Use the same HTTPS origin for the client assets and RPC endpoint. The UI can run on a separate origin.

    import { connect } from "https://marmot.russross.com/static/marmot.js";

    const session = await connect("https://marmot.russross.com");
    const unsubscribe = session.watchInspection({ kind: "courses" }, renderCourses);

The module loads `marmot_browser_bg.wasm` beside itself. If the UI sets a Content Security Policy, allow the Marmot origin for scripts and connections and allow WebAssembly compilation with `'wasm-unsafe-eval'` in `script-src`. Unsubscribe when the view is removed and call `session.close()` when leaving the term.

See the [full client API](https://marmot.russross.com/llm/api.md) and [TypeScript declarations](https://marmot.russross.com/static/marmot.d.ts). For a local TypeScript build, download `marmot.js` and the adjacent `.d.ts` files from `/static/` into the same directory. Keep the deployed JS, declarations and WASM from one build. Use the library session for authentication, synchronization and editing. Reads load the published dataset anonymously. Writes use credentials supplied through `connect` and are subject to server authorization.


Build and publish
-----------------

Install Rust's `x86_64-unknown-linux-musl` and `wasm32-unknown-unknown` targets, Zig, cargo-zigbuild, protoc, Bun and the wasm-bindgen CLI version used by `client/wasm/Cargo.toml`. Run `bun install --cwd client --frozen-lockfile` and `make deploy` with the SSHFS mount active. On the host, restart OpenRC with `doas rc-service marmot restart` after publishing the binary.

The service runs as `russ` on `127.0.0.1:50051`. Install `deploy/marmot` as `/etc/init.d/marmot` and register it in the default runlevel. Import `deploy/Caddyfile` into the host's Caddy configuration. The site serves `/static/*` and `/llm/*` and proxies the gRPC service paths over h2c. The Caddy mappings follow the [reverse proxy](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy) and [prefix stripping](https://caddyserver.com/docs/caddyfile/directives/handle_path) directives.

For routine testing, run `bun run client/repl.ts https://marmot.russross.com` from a checkout with generated WASM bindings. Use `make -C client check` for isolated write tests.

Worker operation
----------------

The worker runs on a Linux machine with memory appropriate for the chosen engines. Build it with `cargo build --release --no-default-features --features worker --bin marmot-solve`. The native worker uses TLS with system roots for HTTPS endpoints. Give each worker a distinct high-entropy token. Store it in a private file named for the worker under the server's `MARMOT_WORKER_CREDENTIALS` directory. The local worker reads the same credential from its own private `MARMOT_WORKER_TOKEN_FILE`.

    MARMOT_WORKER_TOKEN_FILE=/path/to/token target/release/marmot-solve https://marmot.russross.com WORKER MAX_SECONDS MAX_MEMORY_MIB

For a persistent workstation worker, install the binary under `~/.local/bin/` and use `deploy/marmot-worker.service` as a systemd user unit. Set its endpoint, name and limits for the host. The workstation unit advertises one hour and 96 GiB. The server applies the time cap for the requesting role.

Use the browser session API to select an idle worker, start runs and observe or cancel jobs. See the [solver contract](https://marmot.russross.com/llm/solver.md). Build `marmot-report` for verified snapshot exports used by the audit and viewer tools.



Database
--------

The live database is `/home/russ/marmot/db/timetable.db` on the server. To diagnose a running deployment, run SQLite's `.backup` command on the server and copy the completed snapshot over SSHFS for local analysis. For example, run `sqlite3 ~/marmot/db/timetable.db '.backup /home/russ/marmot/db/diagnostic.db'` on the host. Open the copied snapshot locally.

For a fresh term, stop the service and run `~/marmot/bin/marmot-server bootstrap ~/marmot/db/timetable.db TERM START END ADMIN [HOLIDAY...]` on the host as `russ`. Supply the initial password on standard input. Restart the service and use the repository's `data/seed-server` importer against the HTTPS endpoint for Fall 2027. For a development reset, stop the service before replacing the database and its WAL and SHM sidecars, then bootstrap again.
