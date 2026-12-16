Marmot operations
=================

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

Use the browser session API to select an idle worker, start runs and observe or cancel jobs. See the [solver contract](../spec/solver.md). Build `marmot-report` for verified snapshot exports used by the audit and viewer tools.



Database
--------

The live database is `/home/russ/marmot/db/timetable.db` on the server. To diagnose a running deployment, run SQLite's `.backup` command on the server and copy the completed snapshot over SSHFS for local analysis. For example, run `sqlite3 ~/marmot/db/timetable.db '.backup /home/russ/marmot/db/diagnostic.db'` on the host. Open the copied snapshot locally.

For a fresh isolated test term or the final independent development rebuild, stop the service and run `~/marmot/bin/marmot-server bootstrap ~/marmot/db/timetable.db TERM START END ADMIN [HOLIDAY...]` on the host as `russ`. Supply the initial password on standard input. Restart the service and use the repository's `data/seed-server` importer against the HTTPS endpoint for Fall 2027. Before handover only, for a development reset, stop the service before replacing the database and its WAL and SHM sidecars, then bootstrap again.


Integration handover
--------------------

Status is **independent development**. Publishing the integration library and documentation does not end this phase. Use the existing HTTPS endpoint throughout. David develops against the API and needs no operator access. Faculty access expands on this same deployment as roles and workflows become ready.

1.  Agree on the final dataset before accepting shared edits. The current development seed includes historical enrollment. Use the [seed instructions](../data/README.md) only for any remaining pre-handover rebuilds. Verify 585 registrations, 475 physical meetings, 453 placements and 22 unplaced against the original baseline. Document any intentional differences.
2.  Archive the seed sources, overrides, importer revision, generated plan, issue list, release and baseline root privately. Take a consistent database backup and verify a restore on an isolated instance. Keep credentials and database copies outside public paths and version control.
3.  From the operator's [REPL](../client/README.md#administration), sign in as the bootstrap administrator acting as `college-admin`. Verify that the two short account names are unused. Review and commit `policy admin russ on create -- admin david on create`. Stage `password set russ PRIVATE_FILE` and `password set david OTHER_PRIVATE_FILE` separately, reviewing and committing each. Use distinct private files. Keep regular faculty accounts separate. Verify both logins and the explicit administrator role before removing bootstrap authority and clearing its password. Verify ordinary faculty logins have no implicit administrator role.
4.  Rehearse two concurrent editors, stale review and recovery, a denied write, a controlled placement and a solver candidate on isolated data. Check the public [guide](https://marmot.russross.com/llm/index.md) from a client origin without repository access.
5.  Record the handover date, release, database version, verified root and backup location in the private operations record. Update this status, [working instructions](../AGENTS.md#development-deployment) and [roadmap](../TODO.md) together. Retire the development reset permission. From this point the live database owns all edits. Never rebuild it from the archived seed or rerun the importer against it.
6.  Provide David the endpoint, [live skill](https://marmot.russross.com/llm/marmot/SKILL.md), guide, release and account name. Deliver his password privately, separate from agent instructions. Keep destructive tests on isolated instances.


Release and migration procedure
-------------------------------

*   Assign a release in `client/release.json`. Update the API reference, skill, guide and [client change log](../deploy/changes.md) together. For each breaking change give affected calls, replacements, conversion steps and a verification example. Record database steps below with the source and destination versions. Include changes that need no SQL.
*   Add ordered upgrades in `src/store/migrations/` and register them in `src/store/migrations.rs`. Keep fresh schema creation equivalent. Test preservation, failure and reopening. Run `make server-alpine` and rehearse the new binary with `marmot-server migrate COPY.db` against a private SQLite backup. This modifies the copy. Compare integrity, foreign keys, accounts, grants, history, placements and the expected published root.
*   Coordinate a write pause before incompatible changes. Drain active work and stop the service. Keep a final SQLite backup and copies of the previous binary, static assets and documentation together. Publish with `make deploy`, migrate the stopped database with the deployed binary, then start the service. Startup also applies pending upgrades. Keep clients paused until verification succeeds.
*   Compare `marmot-server --version`, `/llm/release.json` and the browser export `release`. Check `PRAGMA user_version`, `integrity_check`, `foreign_key_check`, expected data changes and the public browser example. Reload clients and resume edits. Before accepting writes, a failed upgrade can be reverted by restoring the entire saved set with the service stopped and sidecars kept separate. Once new writes exist, preserve them and repair forward.

### 2026-12-15.1 · schema 0 to 1

Upgrade the preceding workload-aware database with `001-planning.sql` and current schema creation. The new optional fields start unknown. The faculty pool and department event tables begin empty. Earlier closures retain their status without invented events. No expected change to the published root. Historical enrollment is a separate pre-handover import. This release ran against a backup first and preserved the live root on upgrade.
