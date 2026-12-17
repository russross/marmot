Term server
===========

The scheduling server owns one live SQLite database for one term. Start a fresh database for another term. It persists canonical editable records, placement presence, assignments, solve metadata and operation receipts. Rebuild the prepared projection from durable facts at startup. Native clients, browser clients, reporting tools and the term importer use the service. The importer uses the same client session and edits as interactive clients.

Deployment and persistence
--------------------------

One shared deployment serves the UI integration and later faculty use. Keep disposable tests separate. Since the December 15, 2026 handover the live database is authoritative. Never rerun the archived seed against it. Preserve stored data and authorization through ordered migrations. Follow the [release procedure](../doc/deployment.md#release-and-migration-procedure) for the UI baseline and subsequent releases.

SQLite `user_version` identifies the last completed storage migration. Opening an empty store installs the current schema. Opening a recognized older store applies missing upgrades, checks foreign keys and installs the current schema in one immediate transaction. Reject unsupported versions and roll back failed schema changes. The offline `migrate` command opens an existing database and exercises service startup without a listener. Rehearse against a private backup first. An application release identifies compatible server, JS, WASM, declarations and documentation independently of schema version and term snapshot root.


Relational storage
------------------

Store scheduling and authorization facts in typed SQLite tables with natural primary keys. Store relationships in foreign-key columns or association tables. Enable foreign-key enforcement on every connection. Use uniqueness and check constraints for invariants that the schema can express. Use `ON UPDATE CASCADE` for references that follow a renamed key. Rust checks authorization, optimistic preconditions, placement eligibility, and scoring within the same transaction.

The calendar, holidays, time slots, buildings, rooms, room and time tag memberships, departments, programs, faculty profiles, faculty availability, faculty preference lists, courses, and section listings use typed SQLite tables. Foreign keys enforce a room’s optional building, tag membership, department affiliations, and the owners and blocked slots of faculty availability. The server reconstructs their protocol records when it loads the committed graph. Preference lists retain request order and keep empty lists distinct from absent lists. Their faculty, partner, slot and tag references use foreign keys. Foreign keys enforce course departments and requisites, section ownership and listing links, instructor rosters, room and time selectors, and section references in preference requests. Placement presence, raw assignments, and solver metadata also use typed tables. A foreign key binds assignments and metadata to the placement. Raw assignment names can outlive their section, room, or time slot so invalid assignments remain available for optimistic repair. Curriculum rules use typed tables and foreign keys for their program or source section, selectors, and included groups. Authored records are reconstructed for the protocol from their relational representation.

Build and lifecycle
-------------------

    cargo build --features server --bins
    target/debug/marmot-server bootstrap DATABASE TERM START END ACCOUNT [HOLIDAY...] < PASSWORD_FILE
    target/debug/marmot-server DATABASE LISTEN_ADDRESS
    make -C client wasm
    data/seed-server --dry-run
    data/seed-server --apply http://HOST:PORT
    marmot-solve https://HOST WORKER MAX_SECONDS MAX_MEMORY_MIB

Use bootstrap and the seed importer only with new, isolated databases. Local bootstrap creates the term and first administrator atomically. Seeding submits the input graph as one authenticated client draft. The optional seed placement is reviewed and committed through the same client draft path as an interactive placement. See [the import notes](../data/README.md). Keep the term identity stable. Publish initial inputs even when no placement exists. A solver can produce the first placement, including a partial one. Subsequent saves edit that same placement. Reporting tools use `marmot-report` to read verified snapshots. See [the worker protocol](solver.md).

Internal services
-----------------

| RPC | Request and reply |
|-----|-------------------|
| SnapshotSync.BulkLoad | Empty → Snapshot(root, leaves). Each leaf contains a segmented path and exact value bytes. |
| SnapshotSync.GetRoot | Empty → Root(hash). |
| SnapshotSync.GetNodes | NodeRequest(root, paths) → Nodes. Each node carries its path and either bytes or a branch of (key, hash) children. Stale root gives FAILED_PRECONDITION. |
| SnapshotSync.WatchRoot | Empty → stream of Root hints. |
| Accounts.Login | LoginRequest → opaque LoginSession valid for 90 days from login. |
| Accounts.Logout | Empty with session metadata → Empty. Revokes only the supplied token. Repeated revocation succeeds. |
| Accounts.WhoAmI | Authenticated empty request → current account key and the corresponding published root. |
| Accounts.SetPassword | SetPasswordRequest → Empty. A missing password clears the target verifier. |
| PolicyAdministration.Preview | Authenticated PolicyChangeRequest → prospective AuthorizationState. Evaluates the same batch as Apply and rolls back all changes. |
| PolicyAdministration.Apply | Authenticated PolicyChangeRequest → Root. Compares the expected SHA-256 of the canonical AuthorizationState protobuf. Duplicate policy names and unavailable foreign-key targets reject a policy batch with INVALID_ARGUMENT. An optional expected result digest binds the reviewed expansion. All changes are authorized against the original state and published atomically. |
| SolverRuns.Workers | Authenticated stream of available workers and visible active runs. |
| SolverRuns.Start | Reserve an idle worker and prepare the selected live or draft problem. |
| SolverRuns.Watch | Authorized progress stream with a terminal status and optional candidate for the initiator. |
| SolverRuns.Cancel | Authorized request for a graceful stop. |
| SolverRuns.Attach | Worker-authenticated bidirectional stream for dispatch, progress, cancellation and completion. |
| Scheduling.Commit | CommitRequest(operation_id, term, changes, solve_metadata?) → Root. Optimistic conflicts give ABORTED, invalid inputs INVALID_ARGUMENT, and unexpected storage failures INTERNAL. |

Native gRPC and gRPC-Web reach the same service. The server serializes validation, SQLite commit, and publication. It periodically rebuilds an independent projection under the writer lock. On divergence, save a versioned SnapshotAudit of both complete snapshots and publish the database-derived copy. See [Transactions](transactions.md), [Entropy](entropy.md) and [protobuf layouts](../proto/sync.proto).

Shared library boundaries
-------------------------

Core Rust owns scheduling types, criteria, domains, score evaluation, move/undo and preference balancing. Server preparation turns authoritative input into natural-key facts and diagnostics. Shared conversion translates a verified snapshot into compact solver input. SAT and search consume one immutable problem for a run. A solver converts results back to natural keys. Rust clients share Merkle verification. Browser WASM verifies the tree and encodes commits. The JS/TS session owns transport, graph indexing, local query evaluation, subscriptions and input drafts. Rust and WASM share curriculum listing selection. Adapters own presentation and submit user intent.

The Rust core also owns Cedar evaluation and the move preview used by client and server. The server binds identity and decides against current committed state. Changes needing preparation of new inputs require a prepared prospective problem. A client must identify whether it is showing committed, staged or server-prepared values.


Server logging
--------------

The server writes logs to stderr. The service manager supplies timestamps and application identity. The default level emits dataset counts, snapshot roots, diagnostics and active score at startup, along with client attachment, bulk downloads, reconciliation rounds, audit repairs and one outcome line per scheduling or policy transaction. A transaction line identifies the operation, authenticated account, acting context, preconditions, authorization, write outcome and object kinds. The regular account context uses resource-specific grants. The college-admin context selects term-wide authority. Successful transactions report effective placement changes by owning department, count moved activities, identify displacements and record score changes by priority. An input-only edit can change the active score. The score and placement summary compare the actual published states on either side of the serialized transaction.

Set `MARMOT_LOG=debug` to include changed objects and before/after values for changed fields, Cedar decisions and diagnostic policy IDs, delegation chain decisions and reconciled leaf paths. Assignment, placement and solve metadata changes use the placement summary at both levels. Logs omit credentials and tokens.


Deployment
----------

The Alpine deployment uses a static x86-64 musl binary and bundled SQLite. The OpenRC service runs on the deployment host against its local SQLite database with WAL enabled. Caddy terminates HTTPS, forwards native gRPC and gRPC-Web, allows cross-origin UI requests, and publishes browser assets and integration docs under separate routes. See [deployment and UI integration](../deploy/README.md).

Snapshot RPC logs report the peer IP. For loopback connections they prefer a single valid IP in `X-Forwarded-For`, which the deployment's Caddy instance sets from its incoming connection. Other connections and missing or invalid forwarded addresses use the transport peer.

On Russ's workstation, `/etc/fstab` generates a systemd automount for `/home/russ/marmot/mnt` with a 30-minute idle timeout. The SSHFS transport wrapper at `/usr/local/libexec/marmot-sshfs-ssh` runs SSH as `russ` in batch mode and uses that account's `ocean` host alias and multiplexing settings. Deployment accesses the path to trigger the mount, then verifies the SSHFS filesystem before publishing.


Client release check
--------------------

Use the existing application release from client/release.json for the server, hosted MCP and client bundles. Check exact agreement before initial synchronization and on reconnect. Detect stale clients on subsequent client RPCs. Return a distinct upgrade-required result with the expected release. Stop automatic retries on mismatch. Direct the operator to refresh the browser, reload the local bundles or restart the matching hosted process. Preserve unresolved commit recovery. Release, schema version, receipt semantics and term root are independent.


Proposal routing
----------------

Provide authenticated server-streaming Subscribe and anonymous unary Send for [proposal transfer](transactions.md#proposal-transfer). Derive the receiving account from the live session. Register only active listeners. Route an opaque, bounded payload addressed by account name to all current listeners for that account. Remove listeners on unsubscribe, disconnect or loss of authorization. Bound queues and submission rates. No persistent inbox, history or offline delivery.

Report whether a live stream accepted delivery. This acknowledges routing only. The recipient validates the payload. Routing confers no identity, permission, or ability to submit scheduling writes. Keep delivery outside SQLite, the synchronized dataset and scheduling commits.
