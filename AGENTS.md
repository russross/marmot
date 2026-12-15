Marmot
======

Marmot builds a university timetable for one term. Users describe offerings, teaching assignments, facilities, curriculum pressure, and faculty preferences. The server prepares those facts into scheduling activities. Search, SAT, and interactive editors operate on the same activities and scoring contract.

Marmot evolves forward. Add backward compatibility or migration shims only with explicit direction or approval from the project owner.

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
| [Authorization](spec/authorization.md)   | Cedar requests, policies and delegation |
| [Transactions](spec/transactions.md)     | Atomic writes, reviewed effects and retry |
| [Entropy](spec/entropy.md)               | Anti-entropy dataset, byte encoding and reconciliation |
| [Server](spec/server.md)                 | Persistence, RPCs, publication and library boundaries |
| [API](spec/api.md)                       | UI-facing session, inspection, drafts and placement operations |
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


Development deployment
----------------------

*   The UI has yet to connect to Marmot. Iterate rapidly on the server, protocol, and client API as preparation for that first integration. Revisit deployment coordination when the project enters the next development phase.
*   Keep the static Alpine server binary at `mnt/bin/marmot-server` up to date. Run `make deploy` to publish the server, browser assets, and docs. After publishing a changed binary, restart the service with `ssh ocean 'doas rc-service marmot restart'`.
*   Run routine integration checks and seed imports through `https://marmot.russross.com` whenever practical. Use isolated instances for tests that need independent state.
*   Rebuild the development database under `mnt/db/` as needed without warning or confirmation. Make database, protocol, and API changes directly. This phase has no backward compatibility or migration requirements.
*   Treat `mnt/llm/` as a deployment target for the UI client's LLM agent. Maintain the integration guide in `deploy/README.md` and the full API reference in `spec/api.md`, then republish them when the deployed behavior changes. Describe the current interface and setup only. Omit upgrade, migration, and delta notes.
