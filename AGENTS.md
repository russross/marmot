Marmot
======

Marmot builds a university timetable for one term. Users describe offerings, teaching assignments, facilities, curriculum pressure, and faculty preferences. The server prepares those facts into scheduling activities. Search, SAT, and interactive editors operate on the same activities and scoring contract.

Marmot evolves forward. Preserve live data through ordered migrations. UI integration starts December 17, 2026 with release `2026-12-16.3`. Document breaking changes and client upgrade steps from that baseline. Add compatibility shims only with explicit approval.

Use [the roadmap](TODO.md) for project-wide TODOs and [the Fall 2027 review](data/fall2027-review.md) for seed findings. Keep both current as work closes or decisions change.

Binding specifications
----------------------

Preserve the semantics below across implementations. Change the applicable specification deliberately when changing behavior. Sections marked **target** describe accepted design awaiting implementation. Design notes in [the server scratchpad](doc/server.md) and [curriculum proposal](doc/curriculum-design.md) are provisional.

| Specification                           | Responsibility |
|-----------------------------------------|----------------|
| [Input data graph](spec/input.md)       | Authored objects, identities, relationships and wire layouts |
| [Meetings](spec/meetings.md)            | Physical activities, participation, reservations and delegated exceptions |
| [Time slots](spec/time-slots.md)        | Semantic tags, defaults, historical evidence, exceptions and lints |
| [Processed data](spec/processed.md)     | Preparation, activity resolution, diagnostics and projection |
| [Scoring](spec/scoring.md)              | Violations, domains, balancing and incremental evaluation |
| [Authorization](spec/authorization.md)   | Current authorization and retained safeguards |
| [Cedar target](spec/authority.md)        | Target graph, decisions, appointments and configuration |
| [Cedar transition](spec/authority-transition.md) | Implementation order, conversion gates and acceptance scenarios |
| [Transactions](spec/transactions.md)     | Atomic writes, reviewed effects and retry |
| [Entropy](spec/entropy.md)               | Anti-entropy dataset, byte encoding and reconciliation |
| [Server](spec/server.md)                 | Persistence, RPCs, publication and library boundaries |
| [Relationships](spec/relationships.md) | Edge definitions, inverse navigation and evidence |
| [Queries](spec/queries.md)             | Typed selections, projections and subscriptions |
| [Workflows](spec/workflows.md)         | Scheduling tasks composed from queries and transactions |
| [API](spec/api.md)                       | Agent-facing session, inspection, drafts and placement operations |
| [Agents](spec/agents.md)               | Local API access, hosted MCP and interaction boundaries |
| [Solver](spec/solver.md)                | Worker registration, job preparation, execution and results |
| [Search](spec/search.md)                | Random walk, incremental moves and bounded DFS |
| [SAT](spec/sat.md)                      | CNF encodings, priority budgets and proofs |
| [Miscellaneous](spec/misc.md)            | Input preparation practices, faculty chat and solver operations |

Working layout
--------------

*   `src/` contains the Rust scheduling library, preparation, score evaluator, search and SAT engines, server and remote solver. `kissat/` supplies the native SAT backend. Run Rust formatting, Clippy, then affected tests with the applicable features.
*   `proto/sync.proto` declares the internal messages and field numbers. `client/wasm/` and `client/` expose verified state and editing to browser and terminal consumers. Use `make -C client check` for client changes.
*   `data/` contains the Fall 2027 college seed sources, client importer, and audit tools. `archive/` contains separate historical fixtures. Preserve term-specific provenance and exceptions when changing imports.
*   `archive/faculty-coaching/` contains the retired faculty coaching application source. `ui/` and `sheet/` produce viewer and spreadsheet outputs.
*   Trace changes from authored input through preparation, scoring, publication and consumers as applicable. Keep natural keys at protocol boundaries and compact solver indices local to a prepared snapshot.


Shared deployment
-----------------

*   Independent development ended on December 15, 2026. The live Fall 2027 database on ocean is authoritative. Never reset, rebuild from seed or run the importer against it. Use isolated disposable instances for test writes. David uses the API only at `https://marmot.russross.com`.
*   Follow the [release and migration procedure](doc/deployment.md#release-and-migration-procedure) for every release. Migrate stored data and authorization state in place. Test upgrades against private backups before deployment. Follow [backup and recovery](doc/deployment.md#backups-and-recovery) for restores. Keep the shared Litestream service on manual startup.
*   Keep the static Alpine server binary at `mnt/bin/marmot-server` up to date. Run `make deploy` to publish the server, browser assets, and docs. After publishing a changed binary, restart the service with `ssh ocean 'doas rc-service marmot restart'`.
*   Keep `deploy/README.md`, `deploy/skills/` and `spec/api.md` aligned with the public client. Publish them under `mnt/llm/` with `make deploy`. Use `make deploy-docs` for documentation alone against the matching deployed release. For every API change, bump `client/release.json` and add a dated entry to `deploy/changes.md` with affected interfaces, compatibility impact and client migration instructions. State explicitly when no client change is needed. Keep current usage in the guide and skill.
