Recommend modeling this as three related objectives: **curriculum feasibility, additional complete paths, and section participation**. Give each an explicit sequence of count thresholds and priorities. That fits the existing lexicographic scoring and hallpass machinery without introducing a different optimization model.

The important distinction is that a path is a selection of sections, not a sequence of meeting times or room assignments.

Constraint semantics
====================

For a curriculum containing courses \(C_1,\ldots,C_m\), let \(S_i\) be the eligible sections of \(C_i\). A path selects one section from each \(S_i\). It is feasible when every pair of selected sections has nonoverlapping meetings.

Define:

-   \(N\): number of feasible complete paths.
-   \(N_s\): number of feasible complete paths containing section \(s\).
-   A threshold violation: one penalty when a specified count is below its target.

An illustrative policy would be:

| Objective                | Condition | Priority |
| ------------------------ | --------- | -------- |
| Curriculum is possible   | \(N≥1\)   | 1        |
| Every protected section participates | \(N_s≥1\), separately per section | 4 |
| A second complete path   | \(N≥2\)   | 5        |
| More section support     | \(N_s≥2\), separately per section | 7 |
| Further complete choices | \(N≥4\)   | 8        |

These are examples, not proposed final priority assignments. Priority 0 could make feasibility mandatory.

This gives diminishing returns through both weaker priorities and increasingly spaced thresholds. Stop adding thresholds at the cutoff. Unlike the existing section-count discount, these penalties depend on **actual compatible choices in the resulting schedule**, rather than the number of sections offered.

Because the score is lexicographic, weaker priorities are a particularly strong discount: arbitrarily many improvements at priority 8 cannot compensate for one additional violation at priority 7. That is consistent with the current solver, but should be an intentional policy choice.

One subtle difference from existing cliques: with one section per course, curriculum feasibility and a conflict clique describe the same acceptable schedules. Their soft scores differ. A curriculum failure contributes one penalty; the clique contributes one per conflicting pair. The curriculum interpretation seems preferable here, but replacing old cliques would therefore change optimization behavior.

Section participation and robustness
=====================================

Total path count and section participation address different problems. A schedule can have many paths while every path depends on one section of a particular course. Adding the per-section thresholds directly addresses that concentration.

Recommend making protection explicit, either for all sections of a named course or selected sections. General-service courses should not automatically acquire a participation requirement in every curriculum they serve.

There are two useful meanings of protection:

-   **Within a particular curriculum:** each protected section needs support from that curriculum.
-   **Across several curricula:** a section needs support from at least one of its intended audiences.

Start with the first; it has clearer semantics. Summing path counts across curricula can double-count the same student opportunities.

Path count also measures choice, not enrollment capacity. Ten paths sharing a small required section still have a bottleneck. Section participation improves coverage without claiming to solve enrollment allocation. Capacity-aware student assignment would be a separate model.

A later robustness objective could require two section-disjoint paths, but that is substantially stronger than two distinct paths and cannot hold when any required course has only one section. It should not be implicit in “more paths.”

Input and database
==================

The current flow supports a clean separation: Python declares facts, SQL resolves membership and identities, shared Rust preparation handles combinatorial work, and SAT/search consume the same prepared criteria.

Suggested input API:

    add_curriculum(
        name,
        courses,
        path_thresholds,
        participation_rules,
    )

Use typed threshold and participation records rather than positional tuples once the shape is settled. A participation rule would identify its target courses or sections and its own threshold sequence.

Suggested database relations:

| Relation                           | Content |
| ---------------------------------- | ------- |
| `curricula`                        | Stable identity, name, ownership/scope |
| `curriculum_courses`                | Required course members |
| `curriculum_path_thresholds`        | Curriculum, minimum paths, priority |
| `curriculum_participation_rules`    | Protection target and rule identity |
| `curriculum_participation_thresholds` | Rule, minimum paths, priority |

SQL views should expand course members into eligible enrollment choices, canonicalize cross-listings, resolve protection targets, and emit diagnostics. Keep a curriculum with an empty required course visible: silently removing that course would turn an impossible curriculum into a different, satisfiable one.

The existing `section_counts` view is insufficient for this feature. It includes online offerings and manual count overrides, excludes supplemental sections, and collapses cross-listings. Those are useful for the current heuristic, but this constraint needs actual choices and their meeting obligations. An override saying “three choices” cannot supply three concrete paths.

There is an important modeling issue in the current data: some enrollment choices involve multiple scheduled activities. A lecture with required supplemental instruction must bring both meetings into the path. Eventually lecture/lab choices may need the same treatment.

Therefore, the prepared representation should distinguish:

    EnrollmentChoice { id, activities: Vec<SectionId> }
    CurriculumCourse { choices: Vec<EnrollmentChoiceId> }

An ordinary section is a choice containing one activity. A fully asynchronous choice has no timed activities. Its availability must be explicit; an omitted or out-of-scope section must not accidentally become an asynchronous choice.

Most relational processing belongs in SQLite. Path enumeration, compatibility pruning, and count evaluation belong in shared Rust preparation/scoring. Recursive SQL could enumerate products, but would make the combinatorial work harder to bound and reuse.

SAT encoding
============

Two encodings are worth considering.

**Enumerated paths are the simplest first implementation when products are modest.** Generate each structurally valid section-choice tuple once during preparation. Do not enumerate room assignments or time assignments as separate paths.

For each candidate path \(p\), create a Boolean \(W_p\) meaning that path is usable. For every conflicting time assignment between activities selected by the path, add:

    ¬W_p ∨ ¬T[a,ta] ∨ ¬T[b,tb]

Thus, claiming a path requires all its activities to be mutually compatible.

For a target of at least \(k\) paths, introduce hallpass \(H_k\) and encode:

    H_k ∨ (Σ W_p ≥ k)

For a participation target for section \(s\), apply the same constraint to only those paths containing \(s\).

A gated cardinality counter can implement these constraints using the existing counter infrastructure, with an appropriate at-least interface added if needed.

The implication above is sufficient for optimization: witnesses may be true only for genuinely feasible paths, and the count constraint forces enough witnesses unless its hallpass is used. Reverse implications are unnecessary unless the model’s witness values themselves must report the exact path count. Reporting should recompute actual counts from the decoded schedule anyway.

**Bounded distinct witnesses avoid enumerating the full Cartesian product.** For a target \(k\), create \(k\) selections, each choosing one enrollment option per course. Enforce time compatibility within each selection and require every pair of selections to differ in at least one course choice. Gate the requirement with its hallpass.

This directly encodes “there exist \(k\) distinct feasible paths.” It can be much smaller when the path product is large and the cutoff is small, but introduces symmetry and more complicated participation constraints.

Recommendation: measure candidate products on intended curricula before selecting the first encoding. Use enumerated paths if those sizes are manageable; retain bounded witnesses as the alternative for large products. Neither formulation eliminates the underlying combinatorial difficulty.

Shared scoring and search integration
=====================================

The current code loads conflict pairs in `src/sqlite.rs`, represents soft rules in `src/score.rs::Criterion`, converts them in `src/sat_criteria.rs`, and encodes them in `src/sat_encoders.rs`. `src/preparation.rs::compute_neighbors` derives dependencies from each criterion’s participating sections.

Add one shared curriculum definition plus threshold criteria referring to it. Avoid copying the complete path structure into every threshold criterion.

Suggested interfaces:

    prepare_curricula(snapshot) -> Result<Vec<PreparedCurriculum>>
    evaluate_curriculum(input, schedule, curriculum) -> CurriculumCounts
    encode_curriculum_threshold(input, encoding, criterion) -> Result<()>

`CurriculumCounts` should contain a capped total count and capped counts for protected sections. Counts need only distinguish values through the largest configured threshold.

For search scoring, enumerate compatible choices recursively, rejecting a partial selection as soon as it conflicts. Saturate counts at their thresholds. Reaching the global cap alone is not sufficient to stop: protected-section counts may still need more evidence.

Initially, recompute a curriculum when a participating activity moves. All its activities must participate in dependency tracking, because moving one section can change the support count of another. Measure this before adding incremental path caches.

Partial schedules need an explicit policy. A reasonable starting point is to treat unplaced activities as not yet blocking compatibility, while retaining the existing high-priority unplaced-section penalty. This produces optimistic curriculum scores during construction and exact scores on complete schedules. It must be shared by every search evaluation path and tested separately from complete-schedule SAT equivalence.

Implementation sequence
=======================

1. **Settle the semantic contract and inspect workload sizes.** Define enrollment choices, protected targets, partial-placement behavior, and threshold policy. Measure candidate products and domain-pruned products for representative curricula. Record the agreed behavior in the [scoring specification](../spec/scoring.md).
2. **Add relational input and shared preparation.** Update `data/schema.sql`, `data/queries.py`, `src/sqlite.rs`, and `src/input.rs`; add a focused curriculum module for typed choices, validation, and prepared structures.
3. **Implement exact capped scoring.** Extend criteria, penalties, dependency registration, and reporting in `src/score.rs` and related preparation code. Report missing path thresholds and unsupported sections, with example feasible paths where useful.
4. **Add SAT criteria and encoding.** Extend `src/sat_criteria.rs`, `src/sat_encoders.rs`, and counter support as necessary. Ensure shared witness/counter clauses appear in the earliest prepared priority prefix that needs them.
5. **Compare both engines exhaustively on small fixtures.** Cover singleton cliques, pairwise-compatible-but-globally-impossible curricula, several paths sharing a bottleneck, unsupported sections, cross-list aliases, asynchronous choices, required supplemental meetings, impossible thresholds, and partial schedules.

Do not automatically generate both these rules and the existing discounted clique from the same declaration. Retain explicit pair conflicts for independently intended pressure, but make curriculum declarations a separate input concept.

No files changed. The main policy decision before implementation is: **should section participation be protected within each declared curriculum, or may a section satisfy its protection through any one of several curricula?**
