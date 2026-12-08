Term server
===========

The scheduling server owns one live SQLite database for one term. Start a fresh database for another term. It persists canonical editable records, placement presence, assignments, solve metadata and operation receipts. Rebuild the prepared projection from durable facts at startup. Native clients, browser clients, reporting tools and the Python importer use the service. The importer's in-memory SQLite staging and historical comparison databases are independent of the live store.

Build and lifecycle
-------------------

    cargo build --features server --bins
    target/debug/marmot-server DATABASE LISTEN_ADDRESS
    data/seed-server HOST:PORT
    target/debug/marmot-solve http://HOST:PORT sat

Seeding submits one atomic group with an expected-absent term. Keep the term identity stable. Publish initial inputs even when no placement exists. A solver can produce the first placement, including a partial one. Subsequent saves edit that same placement. The native solver CLI currently attempts a subsequent save only for a strict lexicographic improvement. In the interactive workflow, the solver proposes assignments for the invoking user’s draft, which the user submits with their own credentials. A failed final save writes a local SolverRecovery containing the original request, candidate, error and outcome-unknown indicator. It preserves original optimistic preconditions.

Internal services
-----------------

| RPC | Request and reply |
|-----|-------------------|
| SnapshotSync.BulkLoad | Empty → Snapshot(root, leaves). Each leaf contains a segmented path and exact value bytes. |
| SnapshotSync.GetRoot | Empty → Root(hash). |
| SnapshotSync.GetNodes | NodeRequest(root, paths) → Nodes. Each node carries its path and either bytes or a branch of (key, hash) children. Stale root gives FAILED_PRECONDITION. |
| SnapshotSync.WatchRoot | Empty → stream of Root hints. |
| Scheduling.Commit | CommitRequest(operation_id, term, changes, solve_metadata?) → Root. Optimistic conflicts give ABORTED, invalid inputs INVALID_ARGUMENT, and unexpected storage failures INTERNAL. |

Native gRPC and gRPC-Web reach the same service. The server serializes validation, SQLite commit, and publication. It periodically rebuilds an independent projection under the writer lock. On divergence, save a versioned SnapshotAudit of both complete snapshots and publish the database-derived copy. See [Transactions](transactions.md), [Entropy](entropy.md) and [protobuf layouts](../proto/sync.proto).

Shared library boundaries
-------------------------

Core Rust owns scheduling types, criteria, domains, score evaluation, move/undo and preference balancing. Server preparation turns authoritative input into natural-key facts and diagnostics. Shared conversion translates a verified snapshot into compact solver input. SAT and search consume one immutable problem for a run. A solver converts results back to natural keys. Rust clients share Merkle verification. Browser WASM verifies the tree and encodes commits. The JS/TS session owns transport, subscriptions, input drafts and presentation projections. The UI renders session results and submits user intent.

Under the authorization and placement-review targets, the Rust core also owns Cedar evaluation and the move preview used by client and server. The server binds identity and decides against current committed state. Changes needing preparation of new inputs require a prepared prospective problem. A client must identify whether it is showing committed, staged or server-prepared values.
