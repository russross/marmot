Marmot operations
=================

Build and publish
-----------------

Install Rust's `x86_64-unknown-linux-musl` and `wasm32-unknown-unknown` targets, Zig, cargo-zigbuild, protoc, Bun, the Brotli CLI and the wasm-bindgen CLI version used by `client/wasm/Cargo.toml`. Run `bun install --cwd client --frozen-lockfile` and `make deploy` with the SSHFS mount active. On the host, restart OpenRC with `doas rc-service marmot restart` after publishing the binary.

The service runs as `russ` on `127.0.0.1:50051`. Install `deploy/marmot` as `/etc/init.d/marmot` and register it in the default runlevel. Import `deploy/Caddyfile` into the host's Caddy configuration. The site serves `/static/*` and `/llm/*` and proxies the gRPC service paths over h2c. The Caddy mappings follow the [reverse proxy](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy) and [prefix stripping](https://caddyserver.com/docs/caddyfile/directives/handle_path) directives.

During `make deploy`, `deploy/publish-static` precompresses browser assets of at least 64 KiB with Brotli quality 11. It publishes a smaller `.br` sidecar alongside each original. It removes each previous sidecar before replacing its original, then installs the new sidecar. Run deployments sequentially. Caddy's `precompressed br` setting negotiates these sidecars for `/static/*` and serves the original when the client does not accept Brotli. [Caddy file server](https://caddyserver.com/docs/caddyfile/directives/file_server)

On ocean, install the site fragment at `/etc/caddy/marmot.caddy` when it changes. Validate the full imported configuration with `doas caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile`, then reload with `doas rc-service caddy reload`. After publishing static assets, check the WASM and JavaScript URLs with `curl -fsSI -H 'Accept-Encoding: br' URL` and expect `Content-Encoding: br`. Repeat with `Accept-Encoding: identity` and expect the original content type and no content encoding. Static compression requires no client changes.

For read-only inspection use the [Bun preload](../deploy/skills/marmot-local/SKILL.md). Use `make -C client check` for isolated write tests.

For documentation alone, verify the deployed release matches `client/release.json` and run `make deploy-docs`. This checks the router, guide, skills and selected specifications and publishes them together without replacing binaries. The public specification list in `deploy/check-docs` excludes private operational documents. Publication expands links to absolute live URLs and renders repository-only references as plain text. Caddy serves the published `llm/llms.txt` as both the [shared entry point](https://marmot.russross.com/llm/) and [discovery file](https://marmot.russross.com/llms.txt). Verify both URLs and follow the three skill links after publishing.


Worker operation
----------------

The worker runs on a Linux machine with memory appropriate for the chosen engines. Build it with `cargo build --release --no-default-features --features worker --bin marmot-solve`. The native worker uses TLS with system roots for HTTPS endpoints. Give each worker a distinct high-entropy token. Store it in a private file named for the worker under the server's `MARMOT_WORKER_CREDENTIALS` directory. The local worker reads the same credential from its own private `MARMOT_WORKER_TOKEN_FILE`.

    MARMOT_WORKER_TOKEN_FILE=/path/to/token target/release/marmot-solve https://marmot.russross.com WORKER MAX_SECONDS MAX_MEMORY_MIB

For a persistent workstation worker, install the binary under `~/.local/bin/` and use `deploy/marmot-worker.service` as a systemd user unit. Set its endpoint, name and limits for the host. The workstation unit advertises one hour and 96 GiB. The server applies the time cap for the requesting role.

Use the browser session API to select an idle worker, start runs and observe or cancel jobs. See the [solver contract](../spec/solver.md). Build `marmot-report` for verified snapshot exports used by the audit and viewer tools.



Database
--------

The live database is `/home/russ/marmot/db/timetable.db` on the server. To diagnose a running deployment, run SQLite's `.backup` command on the server and copy the completed snapshot over SSHFS for local analysis. For example, run `sqlite3 ~/marmot/db/timetable.db '.backup /home/russ/marmot/db/diagnostic.db'` on the host. Open the copied snapshot locally.

The shared database is authoritative. Never run bootstrap or seed imports against it. For disposable instances follow the [isolated import instructions](../data/README.md#run). Keep test databases and credentials separate from the shared deployment.


Backups and recovery
--------------------

The operator runs `deploy/backup-marmot-database` as `/home/russ/marmot/bin/backup-marmot-database` on ocean. Install with mode 0750 under the existing account. This is a separate installation from `make deploy`. The user's crontab runs it at 05:16 server local time, ten minutes after CodeGrinder.

    16 5 * * * /home/russ/marmot/bin/backup-marmot-database

The job takes a [SQLite online backup](https://www.sqlite.org/backup.html), checks integrity, foreign keys and the term, then compresses with xz. Hard links under `~/marmot/backup/` retain 10 daily, 10 Monday and 12 first-of-month copies. The yearly directory keeps May 11, August 7 and December 24 indefinitely. A retry replaces that day's snapshot. The filtered [rclone sync](https://rclone.org/commands/rclone_sync/) mirrors those rotations to `gs://codegrinder.russross.com/marmot/snapshots` using the GCS credential configured by `/etc/conf.d/litestream`. Keep the destination separate from CodeGrinder's snapshots and from both streaming replicas.

The existing OpenRC service reads `/home/russ/litestream.yml`. Its second database is `/home/russ/marmot/db/timetable.db`. It uses the same GCS bucket and credentials with path `marmot/litestream`, 10-second sync, 24-hour snapshots and 48-hour retention. **Keep Litestream out of all startup runlevels.** After a reboot or VM restore check both databases against remote generations before manually starting the shared service. Coordinate maintenance with CodeGrinder. Never restore over a running service or allow a stale VM to sync over newer backups.

For a private restore check on ocean as russ, use an empty directory and a distinct output name. The installed Litestream is v0.3.13.

    umask 077
    cd ~/marmot
    work=$(mktemp -d db/restore.XXXXXX)
    . /etc/conf.d/litestream
    litestream generations -config ~/litestream.yml "$PWD/db/timetable.db"
    litestream restore -config ~/litestream.yml -o "$work/stream.db" "$PWD/db/timetable.db"
    sqlite3 "$work/stream.db" 'PRAGMA integrity_check; PRAGMA foreign_key_check;'
    bin/marmot-server migrate "$work/stream.db"

For a nightly restore, download the selected dated object with `rclone copyto` using `RCLONE_GCS_SERVICE_ACCOUNT_FILE=$GOOGLE_APPLICATION_CREDENTIALS`. Decompress into another new file with `xz -dc` and repeat the same checks. Compare the root and expected accounts and assignments. Keep recovered credentials and sessions private. Before an actual replacement, stop writes, preserve the current database, WAL and SHM, and coordinate stopping the shared replication service. Keep the old Litestream shadow directory with the old database. Verify recovered data before resuming replication for both applications.


Integration handover
--------------------

**Shared development began December 15, 2026.** The live Fall 2027 database on ocean is the source of truth. Preserve all edits through migrations. The shared endpoint serves David through the API and will gradually open to faculty. Keep tests that write data on isolated instances.

The handover baseline is release `2026-12-15.2`, storage version 1 and authorization schema 7. It contains 585 registrations with historical enrollment, 475 meetings, 453 assignments and 22 unplaced meetings. Only `russ` and `david` held the administrator role at handover. Both logins passed independent API checks. The bootstrap account lost its role, password and sessions. When restoring an older backup verify that retired access stays disabled before reopening the service.

The private `~/marmot/archive/` directory on ocean and the matching GCS prefix `marmot/archive/` hold the original seed package `fall2027-0acb939.tar.xz` and the separate `handover-2026-12-15/` directory with a verified database snapshot, root, release information and checksums. Nightly and Litestream restores independently matched the handover root. Use the latest appropriate recovery point for subsequent edits. The seed is historical evidence only.


Release and migration procedure
-------------------------------

*   Assign a release in `client/release.json`. Update the API reference, skill, guide and [client change log](../deploy/changes.md) together. Verify the Fall 2027 seed and the administrator roles of `russ` and `david`. UI integration starts December 17, 2026 from `2026-12-16.3`. Document compatibility impact and client steps for every subsequent API change, including when no action is required. Record database steps below with the source and destination versions. Include changes that need no SQL.
*   Add ordered upgrades in `src/store/migrations/` and register them in `src/store/migrations.rs`. Keep fresh schema creation equivalent. Test preservation, failure and reopening. Run `make server-alpine` and rehearse the new binary with `marmot-server migrate COPY.db` against a private SQLite backup. This modifies the copy. Compare integrity, foreign keys, accounts, grants, history, placements and the expected published root.
*   Coordinate a write pause before incompatible changes. Drain active work and stop the service. Keep a final SQLite backup and copies of the previous binary, static assets and documentation together. Publish with `make deploy`, migrate the stopped database with the deployed binary, then start the service. Startup also applies pending upgrades. Keep clients paused until verification succeeds.
*   Compare `marmot-server --version`, `/llm/release.json` and the browser export `release`. Check `PRAGMA user_version`, `integrity_check`, `foreign_key_check`, expected data changes and the public browser example. Reload clients and resume edits. Before accepting writes, a failed upgrade can be reverted by restoring the entire saved set with the service stopped and sidecars kept separate. Once new writes exist, preserve them and repair forward.

### 2026-12-15.2 · authoritative baseline

The final pre-handover rebuild included historical enrollment, student groups and room allocation. The transition itself changed account access only. Future storage and authorization changes must upgrade this baseline without recreating the term.

### 2026-12-15.1 · schema 0 to 1

Upgrade the preceding workload-aware database with `001-planning.sql` and current schema creation. The new optional fields start unknown. The faculty pool and department event tables begin empty. Earlier closures retain their status without invented events. No expected change to the published root. Historical enrollment is a separate pre-handover import. This release ran against a backup first and preserved the live root on upgrade.


### 2026-12-16.1 · graph client

Storage remains version 1 and Cedar schema remains 7. No SQL change. Rehearsal against a private online backup preserved the published root, 453 assignments and 22 unplaced meetings.


### 2026-12-16.2 · program delegation and native queries

Storage 1 → 2 runs `002-program.sql` before policy validation. It adds nullable program subject markers to the grant and restriction tables and advances authorization schema 7 → 8. Existing bindings retain null markers. The schema version changes the synchronized root. Rehearsal on an online backup and a second open produced the same new root. Compare all original application columns except the expected version change, including account, submission, assignment and grant rows. Keep the pre-cutover binary, static files, documentation and final database backup together in the private archive on ocean.


### 2026-12-16.3 · agent baseline

Storage 2 → 3 adds private child sessions and grant bindings through `003-dependent.sql`. Schema 8 and the public root stay unchanged. Preserve the parent login tables. Check the two administrator accounts and compare the published root before and after migration.

Build the anonymous MCP executable with the same Bun release used for the browser. The Alpine executable needs libstdc++. On ocean the matching Alpine package library is under `~/marmot/bin/lib/libstdc++.so.6`. Install the [service](../deploy/marmot-mcp) in /etc/init.d, register with OpenRC and install the [proxy configuration](../deploy/Caddyfile) before enabling the new release. The service runs as nobody, loads the public bundle from disk, connects to localhost and listens on 127.0.0.1:50052. Stop marmot-mcp before stopping marmot and start it after the server. Validate and reload Caddy. Verify initialize, tools/list and a published read at /mcp. Keep write tests on disposable services.


### 2026-12-17.1 · conflict traversal

Storage 3 and authorization schema 8 remain unchanged. No SQL migration. The new binary opened a private online backup without changing its checksum or published root. Both administrators, 453 assignments and 22 unplaced meetings were preserved. Refresh the browser and Bun bundles and restart the hosted MCP service with the server. Verify both directions of the conflict relationship against the prepared pairs.


### 2026-12-19.1 · prepared authority and section footnotes

Release candidate. Storage 3 to 18 runs `004-teaching.sql`, then `005-named.sql`, the shared anti-conflict schema then `005-copy.sql` then `006-section.sql`, `007-cross-list.sql` then `008-graph.sql`, `009-manager.sql`, `010-identities.sql`, `011-options.sql`, `012-components.sql`, `013-containment.sql`, `014-joins.sql`, `015-join-members.sql`, `016-placement-ids.sql`, `017-join-schedule-id.sql` and `018-custom-policy.sql`. Verify 488 member IDs, 11 join IDs and Computing management for SD 6110 with UXD 6180 on the December 19 backup. Section and course owner mismatches, unknown rules or direct rule grants and restrictions stop the upgrade for review. The upgrade advances authorization schema 8 to 10. Existing roster rows start with null overrides. Existing grants and credentials are unchanged. Expect a changed root from the authorization version. The storage 17 Alpine backup rehearsal preserved the original 571 roster edges, added ten copied assignments across seven former aliases, retained five cross-listing designations and 453 placements with 22 absences. Reopening produced the same migrated root. Rehearse against a private copy and compare the verified root and permissions. Refresh JS and WASM together. See [client changes](../deploy/changes.md).
