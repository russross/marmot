Miscellaneous semantics
=======================

Import and report workflow
--------------------------

Use the Fall 2027 source and review workflow documented in [the import notes](../data/README.md). The server owns all live scheduling records. The importer stages the input graph in one authenticated client draft. Reports read verified snapshots. The audit and schedule workbook accept a reviewed root and reject a different publication. The workbook records its source root. Export assignments from placed activities in the prepared projection. The audit can report eligibility counts below selected thresholds across the term. The viewer scores the projected placement, and the sheet formatter resolves listings back to their meeting and registration identities.

Solver operation
----------------

SAT minimizes the lexicographic score by bounding violations per level while preserving bounds at earlier levels. Priority zero requires zero violations. Probe order, totalizer leaf ordering, and room-conflict encoding preserve feasibility and scores. A feasible result at a positive minimum hint does not prove that smaller bounds are impossible. Publish only the proven prefix. Search maintains criterion and section score caches, uses move logs for undo, and accounts for every displaced section. Solver runs start from immutable input and keep candidates local until publication. Compare optimization variants on the same fixture, placement and scoring policy.

See the [solver integration contract](solver.md) for worker operation and draft staging.
