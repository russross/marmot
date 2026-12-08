Rust library and CLI boundaries, 2026-11-16
==========================================

The `marmot` package now exposes a library and a thin `marmot` binary. Library consumers disable default features to select only the services they need. This is one library crate with independently selectable components, rather than a workspace of separate crates. No serialization contract or WASM bindings are defined yet.

*   No features: `input` owns immutable input types and availability lists; `solver` owns schedules, placement edits, undo, speculative scoring, and penalty bookkeeping; `score` owns criteria, penalties, and lexicographic scores; `faculty_preferences` owns entropy redistribution and reciprocal shared-day-off merging. `preparation` exposes bundled-preference expansion and dependency-neighbor construction. `print` retains existing rendering/formatting helpers. This configuration has no third-party dependencies.
*   `sqlite`: `sqlite::load_input`, `load_schedule`, and `save_schedule` own database access and existing transactions. The loader loads faculty-owned preferences and shared requests, balances all faculty preferences by entropy, merges reciprocal requests, then builds criterion/section dependencies before returning input. Core code does not depend on SQLite.
*   `search`: `search` owns random walks, warmup, climbing, and bounded DFS. It uses `search_options::GenOpts`; `solve` accepts a `FnMut(&Schedule, &str) -> Result<()>` callback at every previous save point. A callback failure retains the previous behavior of reporting the error and returning the best schedule. Search does not depend on storage or SAT.
*   `sat`: `sat_solver`, `sat_criteria`, `sat_encoders`, `sat_prep`, and `cnf` own SAT preparation and Kissat. `options` owns existing SAT configuration and typed modes. `generate_schedule` accepts the same persistence callback shape and propagates callback errors. Binary probes and completed priority levels invoke it at the existing save points; the certified score prefix is assigned before saving completed levels. SAT does not require search or SQLite.
*   `cli` (default): `cli::run` retains command parsing, input policy selection, schedule printing, and persistence coordination. It enables all services. CLI closures retain placement IDs and call SQLite at the same solver checkpoints. Commands exit successfully after completing work or displaying explicit help. Argument and execution errors print to stderr and exit with status 1.

For example, a Rust consumer can use `marmot = { path = "...", default-features = false, features = ["search"] }`. SQLite and SAT can each be selected separately. The binary requires `cli`.

Placement edits use `solver::move_section`, which displaces hard conflicts and recomputes affected criteria and section scores, returning a `PlacementLog`; `revert_move` undoes that log. Available room/time indices come from each section's input lists. `Schedule::new` starts with all sections unplaced. Callers must provide consistent input indices and build dependencies with `preparation::compute_neighbors` once after finalizing criteria; it expects initially empty section criterion/neighbor lists. Entropy and shared-request preparation must precede dependency construction. Existing callers and loaders retain responsibility for input validity.

Core and search compile for `wasm32-unknown-unknown`. Runtime browser integration is not implemented: existing timing, console output, and random-source behavior remain unchanged. A SQLite-enabled WASM consumer still needs an appropriate SQLite build/runtime integration.


Data input and solver contract
==============================

College dry-run input, 2026-11-09
--------------------------------

`data/` is currently a disposable Spring 2027 college dry run, seeded from the posted per-prefix CSVs in `data/postedschedule/`. The archived computing term remains separate. `data/build` deletes and rebuilds `timetable.db`; it loads the generated catalog, shared rooms and time-slot groups, computing input, department faculty/section imports, and program conflict groups before validating and committing. `data/QUESTIONS.md` records non-computing department assumptions for review. The durable-database migration below remains a proposal, not the current storage model.

Posted imports exclude capacity-zero sections. Faculty identifiers are the posted names except for the existing computing faculty input. Sections without a posted meeting remain unscheduled. Synchronous virtual meetings retain time constraints without a physical room. Most non-computing labs retain their posted room; ordinary lectures may use inferred bell-schedule groups. Explicit time slots allow assigned faculty at those section-specific times outside baseline availability. Block A/B date ranges are recorded in the source CSV but are not used by the solver to distinguish overlaps.

Science lecture room tags now preserve the posted room and add only college-owned SET/Snow lecture halls with at least its provisional capacity. Floated Brown, COE, GCB, and UHB rooms are not generalized to other sections. Ordinary 110- and 170-minute labs may use staggered starts on their posted weekdays, with the posted time retained; specialized split and outside-hours patterns stay fixed. Fifty-minute SI meetings may use weekday daytime slots. The only posted Hurricane Center section has a TBA instructor and retains its room and time; the solver has no campus-travel constraints. The AIP makerspace room stays fixed while its class can use three-credit bell slots.

`posted_schedule.supplemental_offerings` identifies SI using the posted SI attribute and weekly minutes versus credits, with explicit unmarked-section corrections. A supplemental meeting is a separate faculty-free section; `supplemental_instruction` links it to the raw primary section, excludes it from student-choice counts, and adds a hard conflict after resolving cross-listed primary names. Identical physical room, time, and date range are interpreted by department imports as one shared meeting, with multiple instructors assigned to its primary section. Base sections retain their recorded credit values; solver-facing cross-listing rows use the primary section's credits to represent one placement. Same-course cross-listing aliases do not add student-choice placements. Individually authored overrides account for extra fixed meetings of one offering.

The posted subject files' positive-capacity offerings are represented in the database. Department input remains provisional: room groups and capacities, time flexibility, faculty availability, block handling, senior-standing prerequisites, and several special meeting interpretations need chair review. The computing section assignment for IT 1200-01 follows the posted instructor and time; its prior instructor's other preferences retain their relative order. Curriculum models are worksheet-based starting points and deliberately omit some broad electives, individualized courses, and senior seminars pending review; comments identify those choices.


Status: design proposal and implementation audit, 2026-10-18. The current implementation is described separately below. Proposed tables and interfaces do not exist yet. This document plans the input migration; it does not authorize changes to optimization algorithms or scoring semantics.

The target is a durable SQLite database as the primary home of inputs, with scripts used for initial seeding and subsequent explicit imports. Administrators and faculty edit those same input records through validated transactions. Database views implement scheduling policy. Both solvers consume a compact, versioned output contract. Rebuilding derived data never deletes editable inputs or schedule history.


Established requirements
------------------------

*   Curriculum conflict priorities occupy 0–9, with smaller numbers stronger. Priority 0 survives every automatic filter and discount. Faculty stated ranks occupy 10–99; balanced effective priorities occupy 10–49.
*   Compute conflicts within each program, apply program-specific exceptions, then merge programs by minimum priority. Keep a small number of meaningful tiers. Broad, lower-tier elective requirements are explicitly ignored for scheduling, not assigned a weak tier.
*   Count online and other unscheduled offerings when discounting conflicts. Actual term offerings determine participation; catalog rotations are advisory. Preserve prerequisite/corequisite information even for courses outside the scheduling scope.
*   Anticonflicts are manual rules: one specific section must use the exact same time slot as any member of a group. Matching starts alone is insufficient. Preserve this semantics in both solvers.
*   Inputs, corrections, policy annotations, and overrides must round-trip through an editing UI without reconstructing Python. Preserve individual faculty requests through expansion and reprioritization. Solver cleanup concerns data loading and representation, not changes to search or SAT algorithms.


Current operation and audit baseline
------------------------------------

`data/build` creates Spring 2027. It deletes its working-directory `timetable.db`, loads `data/schema.sql`, creates the term and holidays, and invokes `courses.build_courses`, `computing.build_pre`, `computingfaculty.build_faculty`, and `computing.build_post`. It validates reciprocal shared-day-off preferences and commits. This disposable-build lifecycle must end before direct database editing starts.

The inspected `data/timetable.db` contains 334 courses, 82 sections, 61 distinct scheduled sections, six program records, and 31 conflict rules. Its canonical unordered conflict counts by priority are: 0:103, 1:117, 2:53, 3:8, 4:16, 5:77, 6:47, 7:11. These describe the existing database, not a freshly rebuilt or approved submission. `data/build` and the database identify the term as Spring 2027; the separate faculty app deliberately uses live assignment data and historical faculty input rather than treating this file as the final faculty submission.

### Catalog to term offerings

`data/scrape` fetches course descriptions for the configured prefixes, extracts credits, rotations, and referenced prerequisite/corequisite course codes, adds corrections, and emits `courses.py`. It flattens prerequisite Boolean expressions into edges. Concurrently permitted prerequisites are represented in both `prereqs` and `coreqs`. Senior-project prerequisite additions and ECE/MTRN corequisite corrections live inside the scraper. These corrections are policy/data inputs that must become visible records.

`data/queries.py` populates SQLite through a transaction. Section names encode their course; omitting credits infers the fixed catalog value when one exists. Explicit NULL records unknown credits. Room/time tags define allowed sets. Exact time-slot tags can bypass an assigned faculty member's base availability for that section only. All assigned faculty must be available. Soft room/time preferences intersect allowed options and never add options.

`sections_to_be_scheduled` selects sections with time tags and maps cross-listed aliases to their primary section. Sections without time tags remain in the database and count toward multiple-section discounts. Secondary cross-listed sections cannot own faculty, room tags, or time tags. The present model has one repeated weekly meeting pattern and at most one assigned room per scheduled section.

Faculty IDs preserve eight digits including leading zeros. Faculty phone and workload bounds, course format, and section credits, actual workload, capacities, and campus are optional planning inputs. Each format can supply faculty workload credits and 50-minute meeting hours per student credit and indicate whether meetings are normally scheduled. An editor can suggest credits times the workload multiplier. The saved section workload is the total, can differ from that suggestion, and survives later format edits. Meeting flags, workload, and capacities do not change placement domains or scores.

The spreadsheet exporter uses each registration listing's own credits, workload, capacities, campus, and course format, and the primary instructor's ID. Unknown credits and workload export as blank. Missing capacities, campus, format, and ID retain the exporter's existing defaults where available.

### Curriculum to conflict pairs

`undiscounted_conflict_pairs` expands course/course, course/section, and section/section cliques using original listing identities and groups by program and ordered raw section pair. Within a program, the strongest boost wins; the weakest reduction can weaken or cancel it, but a hard boost survives reductions. Reductions alone introduce no conflict. Programs then merge by minimum priority for each raw pair. Only listings whose physical meeting is scheduled survive this view; its section names can be cross-listing aliases.

`prereq_transitive_closure` unions directed prerequisite and corequisite edges, computes reachability, and removes directly listed corequisite pairs. `conflict_pairs` checks this relation in both directions using original courses. It then adds five priority levels for each additional section at either original course and drops results reaching 10. Same-course spread rules skip this discount. Only then do surviving relationships map to representative sections and merge by minimum priority, removing self-pairs and exporting representative departments. Same-faculty pairs are added as hard conflicts after curriculum processing. Both orientations are exported; the Rust loader selects one and constructs symmetric hard-conflict adjacency.

Cross-listing invariant: a common physical meeting does not erase its listings' distinct degree roles, prerequisites, reductions, or student-choice counts. ECE 4010-01 represents MTRN 4010-01, whose prerequisite path includes MTRN 3505; the latter pair must be excluded even though the ECE course has no such path. Conversely, another listing's surviving curriculum rule must still contribute. Representative selection must not change the resulting pressure. `data/test_dry_run.py` covers all four pairing shapes, listing-local reductions, course-specific discounts, self-pair removal, department normalization, and representative independence. Curriculum calculations must never substitute the representative's course for the originating listing's course.

Broad elective pools are omitted when students choose only a modest fraction, particularly across programs or departments. Focused pools such as CS mathematics remain valid. `data/QUESTIONS.md` records pool-by-pool judgments for chair review. Biotechnology tracks have separate priority-3 internal/core groups, without a combined cross-track clique. Requirement-level choice availability is deferred; current alternative groups still penalize each alternative against the core independently.

The November 10 review removed Bioinformatics, Biochemistry, four Engineering, three Design, and EEES Geoscience broad elective groups. Focused Chemistry, Mathematics/Applied Mathematics, Geological Sciences, and Natural Sciences organismal groups remain provisional judgments, alongside inherited Computing policies, all recorded in `data/QUESTIONS.md`. That decision register also preserves the 50 initial posted priority-1 overlaps, chair-specific import questions, administrator decisions, fixed-domain findings, and feature limitations. The corrected posted CS 1410-02 meeting is MW 15:00–16:15. Re-evaluating placement 17's old coordinates gives 13 priority-1 overlaps and zero priority-5 overlaps, versus 14 and 44 before these changes; this is not a new optimized result. The build clears those saved placements.

The initial fixed-domain audit found 167 singleton sections, including 70 entirely within weekday 09:00–16:30. None were narrowed from a multi-slot tag set by faculty availability: the import rules/tag definitions supplied a singleton. Exact posted-slot lecture whitelists miss ordinary MWF-noon and MW-morning lectures; credit-based branches miss unusual contact-hour arrangements; BTEC fixes all hands-on offerings; lab recognition relies on titles and limited days/durations/whole-hour starts. The shared grid omits 14:00 starts for 170-minute labs and 15:00 starts for 110-minute labs despite the helper accepting those starts. This pass documents candidates and does not broaden time domains.

Current computing policy contains information beyond the degree requirements: priority-5 within-track rules and a priority-7 cross-track rule for Data Science; a special CS 4995 rule; explicit same-course section spreads; five anticonflicts; and section-count overrides of one for CS 4600 and SE 4600. Import these as explicit policy records, not inferred catalog requirements. IT and IT DevOps currently share a program record; the target should identify the published programs separately while retaining shared requirements.

### Faculty to solver criteria

The seed writes one header per faculty list and one typed request per position to `faculty_preference_requests`. Request IDs identify sets of room tags, time tags, or sections independently of position. An editor can move or delete a request in one transaction. The ranked view orders each owner's soft requests by position and assigns contiguous ranks starting at 10. The importer resolves each `UnavailableTimeSlot` to weekday intervals and subtracts those minutes from base availability in the same transaction. Only soft requests receive positions. The current solver input supports up to 90 soft requests per faculty member.

`sqlite::load_input` reads faculty-owned effects, expands bundled criteria, computes effective priorities with entropy balancing, and merges reciprocal shared-day-off requests before building criterion dependencies. SAT and search consume the resulting priorities. The current development database is freshly seeded from the scripts.

Time ranges are half-open. A five-minute cell is named for its start, so 23:55 is the last cell of a day and 24:00 is its exclusive end. Recurring weekday sets and interval overlap approximate intersection of occupied five-minute cells on actual semester dates. Availability stores the union of available minutes per weekday.

Shared-day-off requests preserve two stated ranks, join both higher-ranked preference prefixes for entropy calculations, and become one scored criterion. Individual day-off requests remain separate. Faculty gap/cluster rules, room-switch counts, the first-short-cluster waiver, and threshold deduplication have existing scoring semantics; changing data representation must preserve them. The authoritative implementation references are `src/score.rs`, `src/faculty_preferences.rs`, and `src/sat_encoders.rs`, with behavior documentation in `src/AGENTS.md`.

The faculty app already has typed submissions, stale-write checks, and structured historical states. Its flow is installed semester JSON plus a live assignment workbook, then validated submissions embedded in generated Python files. `app/scripts/install_semester.py` extracts historical Python with AST parsing. `app/src/timetable_chat/preferences.py` validates, renders, and atomically saves snippets. Replace those persistence/import boundaries, retaining its useful submission model, assignment provenance, and distinction between absent faculty, faculty without input, and faculty with input. No new login system is part of this plan; administrative versus faculty ownership describes edit authority at the service boundary.

### Findings requiring explicit migration treatment

| Finding | Evidence and treatment |
| ------- | ---------------------- |
| Hard curriculum conflicts can disappear | The prerequisite `WHERE` clause applies even when priority is 0. An isolated in-memory fixture confirmed the loss. Correct this under the established hard-survival requirement; no such pair was found in the inspected term database. |
| Corequisite-only chains suppress endpoints | An isolated A-corequires-B-corequires-C fixture produces an A/C prerequisite exclusion. Recommend requiring a strict prerequisite edge somewhere on a suppressing path; keep this separate from a representation-only migration. |
| Prerequisite alternatives lose their logic | The scraper stores referenced codes, not AND/OR structure. Retain this as an explicitly named scheduling heuristic until a separate policy decision changes it; do not describe reachability as proof that concurrent enrollment is impossible. |
| Section discovery depends on surviving options | `load_sections` discovers sections from available time rows. A scheduled section with no options can disappear or cause a later missing-reference error. Export the section roster independently and report empty domains explicitly. |
| Input provenance is lossy | Unknown conflict courses can be printed and skipped; catalog corrections are embedded in code. New imports must distinguish unresolved references from intentionally excluded courses and retain request/correction identity. |

Other relevant limitations: cross-listing normalization must remove self-pairs and preserve all contributing course identities before discounts; empty anticonflict groups can disappear through joins; and the default database path in `src/main.rs` is working-directory-relative (`../data/timetable.db`). These are input-contract work, not solver algorithm work. Root and `data/` currently have no Makefile; add explicit build/check entry points during implementation.


Degree-sheet model and ingestion
--------------------------------

The published bachelor inventory is seven Computing programs, four Mathematics program/emphasis entries, three Design emphases, and four Engineering programs. BA/BS alternatives may share a scheduling projection when their differences are outside the owned courses. Integrated Studies, associates, certificates, and graduate programs are outside automatic program ingestion here. Existing graduate section offerings remain valid timetable inputs. Sources: [Computing](https://catalog.utahtech.edu/programs/computing/), [Mathematics](https://catalog.utahtech.edu/programs/mathematics/), [Design](https://catalog.utahtech.edu/programs/design/), and [Engineering](https://catalog.utahtech.edu/programs/engineering/).

Representative requirements establish why sets alone are insufficient:

*   [Software Engineering](https://catalog.utahtech.edu/programs/computing/software-engineering-bs/) has a database alternative, a choice of a complete track, and track courses that also appear in an elective pool. An alternative is local to its requirement, not a universal course-pair cancellation.
*   [Data Science](https://catalog.utahtech.edu/programs/computing/data-science-bs/) requires two tracks, and its capstone course is taken twice. Choosing two bundles requires cross-bundle conflicts, unlike choosing one. Repeat requirements are not multiple distinct course identities.
*   [Interaction Design](https://catalog.utahtech.edu/programs/design/design-interaction-design-bs/index.html) allows DES 1100, a bundle of DES 1101/1102/1103, or a skills exam. The bundle's internal requirements survive even though it competes with other alternatives.
*   [Mathematics](https://catalog.utahtech.edu/programs/mathematics/mathematics-ba-bs/index.html) has a MATH 2200/CS 2100 alternative, variable-credit electives, and MATH 4100 in both required and elective lists. Preserve and flag overlap rather than silently deciding double-counting policy. The sample graduation plan is advisory evidence, not an override of the requirement table.
*   [Computer Engineering](https://catalog.utahtech.edu/programs/engineering/computer-engineering-bs/index.html) has course/lab bundles, fractional credits, prefix/range elective selectors with exclusions, and subset credit limits. Credit counts cannot generally be converted to course counts. Broad pools can be stored but ignored for scheduling.

Store two related structures: course-set expressions describe which courses belong to a pool; requirement trees describe how students use courses or bundles. Neither structure stores generated conflict pairs as editable input.

### Proposed catalog and requirement tables

Table notation lists important columns and keys, not complete DDL. IDs are stable database identities, independent of display names and list position. Foreign keys, unique keys, and discriminant checks are required. Child rows are typed relations rather than opaque JSON blobs.

| Table | Shape and ownership |
| ----- | ------------------- |
| `source_documents` | `source_id PK, url, catalog_year, fetched_at, content_hash, source_text`; immutable imported evidence, including headings/footnote locators referenced by records. |
| `catalog_revisions`, `course_facts` | Revision ID, source ID; `(revision_id, course_id) PK`, code, title, owning department, credit range, rotations. Retain external referenced courses; ownership is a separate scheduling decision. |
| `catalog_corrections` and typed correction details | Stable correction ID, target fact/edge, action, value, reason, author, revision. Corrections overlay imported evidence and survive re-import. Include de facto prerequisite additions with an explicit policy origin. |
| `programs`, `program_versions` | Stable program ID, department, award/emphasis; version ID, catalog revision, source ID, root requirement, review state. A term explicitly selects applicable versions; old cohorts need not disappear when a new catalog is imported. |
| `course_sets`, `course_set_nodes`, `course_set_edges` | Named reusable expression roots; node kinds `members`, `selector`, `union`, `intersection`, `difference`; ordered children for difference. Acyclic expressions, revision-bound evaluation. |

| Table | Shape and ownership |
| ----- | ------------------- |
| `course_set_members`, `course_set_selectors` | Explicit course IDs; or typed prefix, numeric range, and suffix policy. No executable SQL predicates. Exclusions are set difference. New catalog matches produce a reviewable membership diff. |
| `requirements`, `requirement_children` | Version-owned nodes with label, source locator, kind; parent/child/order. Kinds: `course`, `all`, `choose_children`, `choose_courses`, `choose_credits`, `noncourse`. Shared sets can be referenced by multiple requirement occurrences. |
| Typed requirement details | Course ID and required repetitions; selected-child count; course-set ID and required course count; course-set ID and credit minimum/maximum; or noncourse evidence. Credit quantities use exact scaled integers or decimal serialization, not binary-float equality. |
| `requirement_limits` | Requirement, subset set, minimum/maximum credits or count, repetition cap, and documented double-counting scope. Preserve constraints even when irrelevant to the scheduling projection. |
| `requirement_scheduling` | Requirement ID, mode `include`/`ignore`, exposure tier, cross-child tier, reason, origin `manual`/`suggested`/`imported`. Ignoring a node prunes its scheduling subtree. Effective policy is separate from source requirements. |

Keep an actual requirement tree per version; reuse course sets, not mutable requirement nodes with multiple parents. This makes context and UI editing unambiguous. A requirement occurrence can be included in one program and ignored in another. A course appearing through two requirements retains both occurrences until pair contributions are merged.

An LLM extracts typed draft requirements with source locators and explicit unresolved items. It never invents priorities from prose or executes generated SQL/Python. Deterministic validation checks course resolution, tree shape, counts, credit units, and references. Initial review maps retained requirements to a few named tiers and marks broad pools ignored. Later imports create a source and requirement diff; they do not overwrite edited records or annotations. Matching uses stable external keys/locators plus explicit reconciliation when a heading changes, not an LLM guess that silently transfers overrides.

Noncourse requirements such as grades, residency, and exams are retained as evidence without scheduling effects. General education and broad elective universes need not be enumerated merely to ignore them. An unresolved included requirement prevents activation; an explicitly ignored requirement can retain source text without full normalization. A catalog change to an ignored pool should not require new conflict work unless its scheduling annotation changes.


Clique inclusion workflow
-------------------------

Implemented 2026-10-24: reusable membership extends the current clique model independently of the proposed requirement-tree migration. Direct members remain in `conflict_courses` and `conflict_sections`; `conflict_includes(program, conflict_name, included_conflict_name)` stores edges with a composite primary key and same-program foreign keys to both `conflicts` records. Multiple included groups are supported. Database triggers reject self-inclusion and transitive cycles on insert/update. Deletion of referenced groups is restricted so an edit cannot silently remove inherited membership; existing rename cascades update references.

`DB.make_conflict` accepts keyword-only `include: Sequence[str] = ()`, naming groups in the same program. Existing positional calls remain valid, and an empty direct member list permits a union-only clique. Included groups must exist before the call; this avoids deferred reference validation and matches the existing seed order. Python stores edges rather than copying members and raises a descriptive error for missing groups. Failed calls roll back the transaction using the existing API convention.

A recursive `conflict_membership_closure(program, conflict_name, source_name)` view starts with each group's own identity and follows include edges using `UNION`, not `UNION ALL`. Separate `expanded_conflict_courses` and `expanded_conflict_sections` views join that closure to direct members and deduplicate by receiving group and member. All four pairing branches in `undiscounted_conflict_pairs` consume those expanded views. Expansion precedes section enumeration and cross-listing normalization. Each receiving clique applies its own priority and boost/reduce mode to the entire expanded membership; inclusion does not inherit rule settings or exceptions. Source cliques still contribute their own rules independently. Existing per-program reductions, cross-program merging, prerequisite filtering, section-count discounts, and the Rust `load_conflicts` contract remain unchanged.

An isolated in-memory copy of the existing `data/timetable.db` replaced 103 repeated course memberships with six edges: CS core electives includes core requirements; CS math/science includes core electives; IT core electives and DevOps requirements each include core requirements; IT DevOps electives includes DevOps requirements; IT BAP electives includes core requirements. Both complete output relations matched exactly: 1,436 `undiscounted_conflict_pairs` rows and 864 `conflict_pairs` rows, including both orientations. The expanded queries took about 0.03 and 0.04 seconds respectively in this small fixture; this is feasibility evidence, not a scale benchmark. A redundant direct/transitive include preserved output, and recursive closure terminated with a deliberately introduced cycle; production validation must still reject cycles because their membership semantics are unintended.

Do not infer inclusion merely from labels or apparent nesting. Data Science's individual track cliques include core courses, whereas `all tracks combined` directly lists only track courses. Including those full cliques broadens that group's membership. Preserve it as an explicit list unless separately modeling reusable membership-only sets. Same-program membership reuse is sufficient for the demonstrated nesting; cross-program references and reusable sets independent of conflict rules are separate extensions.

The current `data/computing.py` uses 14 include links: the six demonstrated above plus three Data Science tracks and five Software Engineering tracks each including their own core requirements. This removes 272 repeated course memberships. Rebuilding `data/timetable.db` preserved all 482 expanded course memberships, eight section memberships, 1,436 undiscounted conflict rows, and 864 final conflict rows against a fresh pre-change source build. SQLite integrity and foreign-key checks passed. Existing audit findings were identical: missing spring offerings, credit/time mismatches, unmatched room preferences, and section-numbering issues. Archive inputs were not modified.


Tier policy and pair generation
-------------------------------

Recommend manual tier annotations initially. A selection ratio is not enough: seven of ten courses, two of three tracks, and twelve variable credits have different meanings, and the existing Data Science 5/7 distinction is deliberate. The LLM can suggest annotations by matching previously reviewed shapes, but only persisted effective annotations drive SQL. Do not introduce a continuously valued probability model.

`curriculum_tiers(tier_id PK, label, priority)` stores the small shared vocabulary; numeric priorities remain explicit. A requirement can have an exposure tier and a cross-child tier because participation against outside requirements and participation against sibling choices are different decisions. A separate override table can replace either annotation for a program version or a term without editing imported requirements. Resolve term override before version override before the stored annotation. Reject duplicate overrides at the same scope.

### Recursive scheduling projection

Each included node produces exposed course occurrences and internal unordered pair contributions. Every exposure has a priority; every pair has a priority and a source requirement ID. Ignored nodes and noncourse nodes produce neither. Here `max` weakens a conflict and `min` chooses the strongest contribution.

1. A course leaf exposes its course at its effective annotated tier and produces no internal pair. A pool expands to distinct course children. Repetitions remain metadata; they do not create self-conflicts.
2. An `all` node retains every child's internal pairs and joins exposed occurrences from different children. A `choose_children(k)` node does likewise when `k >= 2`; when `k = 1`, it retains internal pairs but creates no cross-child pairs. `choose_courses(k)` follows the same rule over course leaves.
3. A new cross-child pair has priority `max(left_exposure, right_exposure, node_cross_priority)`. An absent cross priority contributes no additional weakening. Exposing a course to the parent uses `max(child_exposure, node_exposure_priority)`. Parent exposure does not retroactively weaken a child's internal pairs.
4. Retain occurrence context through joins. Canonicalize the course pair and merge contributions with `min` only after generating compatible contributions. A pair omitted by one choice can still arise from another included requirement. Same-course pairs are discarded; explicit section-spread rules are separate.
5. Apply program pair overrides to the completed program contribution, then merge active program versions/programs by `min`. Apply term scope and offering expansion later; filtering courses must never change a published “choose seven” to “choose all remaining.”

For ordinary cumulative tiers, required leaves expose at A and the selected elective pool exposes and pairs internally at B. The root `all` creates A/A pairs at A and required/elective plus elective/elective pairs at B. There is no repeated list of required courses.

For Data Science, each track's `all` node creates internal pairs at 5 and exposes at 5. The `choose_children(2)` parent creates cross-track pairs at 7 while still exposing at 5. The root joins core exposure 1 to track exposure 5 at 5. Existing within-track 5 / cross-track 7 behavior therefore needs no hand-expanded cliques. For a one-track program, the choice parent creates no cross-track pairs. An ignored elective pool does not reconnect those tracks.

For the database alternative, `choose_children(1, CS 4307, IT 2300)` exposes both at the core tier but creates no pair between them. Each conflicts with other included core courses. This removes the routine need for a blanket cancellation. If another included requirement independently creates that pair, it survives; an explicit program-pair override can express a stronger advising exception.

Implement the recursive description using occurrence/ancestor relations, not recursive aggregation unsupported by SQLite. Recursive CTEs enumerate acyclic paths and propagate exposure floors. Ordinary joins identify the lowest common ancestor of two leaf occurrences and their distinct immediate branches; that ancestor's choice rule determines whether the pair is generated. Apply `MIN` grouping in subsequent nonrecursive views. Set membership can be evaluated by validated topological depth in derived cache tables when nested intersection/difference requires it; this deterministic database compilation is transactional, revision-keyed, and replaceable, never a second editable source of truth. Start with views for the common explicit-member and selector cases and measure before caching.

### Credit requirements and limits

Do not build a full degree-audit or feasible-plan enumerator as part of timetable input. For an included credit pool, use the reviewed tier to generate conservative potential pairs among pool courses and against other included requirements. Explicit one-option alternatives use choice nodes; credit arithmetic alone does not establish exclusivity, since excess credits, variable credits, repeated courses, and overlapping requirements complicate that inference.

Store subset limits and double-counting rules faithfully, but label their scheduling interpretation: `conservative_pairs` unless a reviewed structural projection or explicit pair override supplies a more precise rule. Do not claim that every produced pair can occur in an exact minimal graduation plan. Most wide-open pools are ignored entirely. If precise credit-allocation reasoning later proves necessary, extend the policy explicitly with fixtures before adding a new evaluator.


Persistent term input and editing transactions
----------------------------------------------

Use one durable database with term-scoped offerings, assignments, preferences, and overrides; keep versioned catalog/program inputs reusable across terms. Existing single-term data imports into one term. Source revisions, term input revisions, and solver contract versions are different identities.

| Tables | Main fields and invariants |
| ------ | -------------------------- |
| `terms`, `term_program_versions`, `term_course_scope` | Term dates/holidays, selected program versions, owned course IDs. Prefix ownership rules seed explicit course ownership; course overrides handle exceptions. Do not infer faculty affiliation from course ownership. |
| `offerings` | `offering_id PK, term_id, course_id, section_code, credit_value, status, scheduling_mode`; unique term/course/section identity. Distinguish active, tentative, cancelled and scheduled versus unscheduled. Explicit activation policy controls whether tentative rows contribute. |
| `activities`, `activity_offerings` | One schedulable activity owns room/time domains and faculty assignments; cross-listed offerings reference it. Normal offerings have one activity, unscheduled offerings none. Keep each registration identity and its credits without requiring aliases to share credits. |
| `activity_faculty`, room/time domain tables | Typed room and time tag targets, explicit concrete choices, and an explicit base-availability exception for selected times. Course defaults seed or supply visible defaults; activity overrides remain visible. No mixed string tag namespace. |
| `course_alternative_count_overrides` | Term/course/count/reason. Default count includes active online and unscheduled offerings, with cross-listed aliases of one activity counted once per course. Use the override for senior-project coordination, restricted alternatives, or other advising knowledge. |

Activities initially retain the solver's single-pattern/single-room shape. Engineering lecture/lab courses can be separate activities with curriculum conflicts. A section requiring multiple different weekly meeting components, linked lab-section registration, or date-limited sessions is not solved by renaming a time-slot field; diagnose unsupported inputs before activation. Extending these constraints would require separate solver work. A fixed externally scheduled activity is represented with a singleton domain, so it occupies faculty time and can conflict normally.

A broad catalog ingestion must not discard external intermediate prerequisites. Actual pair export includes only activities in the run's owned course scope. External program requirements can still motivate conflicts between two owned courses. Out-of-scope endpoints generate no scheduling constraint unless represented as explicit fixed activities. Shared faculty across excluded courses must therefore either have those fixed activities included or have equivalent availability blocks; dropping them silently would misrepresent availability.

The write service owns validation and transactions; SQLite owns keys, referential integrity, discriminant/range checks, and declarative derivation. A save checks an expected revision, validates the entire changed aggregate and affected cross-record constraints, writes all rows, increments the input revision, and commits atomically. Invalid saves leave the previous state intact. A catalog import stages a new revision; activation is a separate explicit import operation. Faculty saves are normal edits, not an additional approval workflow.

Scripts become clients of these operations. Initial seeding refuses to overwrite an existing populated target. Subsequent imports merge by stable identity and expected revision, show deletions and changed evidence, and preserve manual corrections/overrides. Never rerun destructive `data/build` against the durable database. Database migrations are incremental schema transactions. Export/import round trips preserve IDs and revision information; source snapshots and override history permit explaining changes without retaining executable Python as the authority.


Overrides and automatic processing order
----------------------------------------

Use typed override relations, not a universal rule language. All overrides carry a stable ID, reason, author, and revision; term-local overrides expire with their term. An explicit `suppress` action replaces the old NULL-as-cancellation encoding. A `set` action requires a priority. Priority-0 sources are immutable to softening operations: to remove one, edit or deactivate that particular hard source explicitly. Shared-faculty and room-exclusivity constraints cannot be cleared by curriculum overrides.

| Override | Application point |
| -------- | ----------------- |
| Catalog correction / scheduling requisite annotation | Before effective requisite graph construction; preserve imported evidence. |
| Requirement scheduling override | Before projection; may include/ignore a group or replace exposure/cross tiers. |
| Program course-pair override | After all contributions for that program, before merging programs. Set can introduce a pair; suppress removes only that program's soft contribution. Other programs still protect it. |
| Term course-pair override | After program merge, before discounts. Replaces or suppresses a soft pair for this term; set can introduce one. |
| Term activity-pair override | After expansion and automatic adjustments; exact final soft priority or suppression. Applies even to an automatically removed soft pair. It cannot weaken a hard source. |

Program pair overrides can have persistent version scope or term scope; a term row wins over its version row. At each stage, at most one active override exists for the same canonical pair and scope. Exact activity overrides win over course defaults for soft contributions. Keep suppressed pairs in the explanatory relation even though the solver relation omits them.

### Proposed SQL stages

| Stage/view family | Meaning |
| ----------------- | ------- |
| `effective_catalog_*`, `resolved_requirement_*` | Imported evidence plus corrections; resolve course sets against pinned catalog revisions and apply include/ignore and tier annotations. |
| `program_pair_contributions`, `program_course_pairs` | Recursive pair projection, provenance, local exceptions, then program-local minimum. |
| `merged_course_pairs` | Minimum across selected programs/versions, followed by term course-pair overrides. No prerequisite or section discount yet. |
| `effective_requisite_edges`, `requisite_paths`, `course_alternative_counts` | Full graph and alternatives, including unscheduled/out-of-scope courses as appropriate. Expose why a path or count applies. |
| `activity_pair_contributions`, `effective_activity_pairs` | Expand original course pairs to activities; adjust each contribution using its original course identities; merge canonical activity pairs, apply final activity overrides, and add hard shared-faculty pairs. |

For each expanded contribution: retain priority 0 immediately; otherwise apply requisite suppression, then the section discount. Preserve the current discount `p + 5 * ((count_a - 1) + (count_b - 1))`, with each count at least one, and omit results at least 10. Explicit same-course activity spreads bypass this discount. Keep hard rules and original course provenance through cross-listing expansion; never discount using an arbitrarily chosen alias course. Merge all surviving contributions by minimum priority and remove self-pairs.

For prerequisites, retain directed source edges with kind `strict_before` or `concurrent_allowed`, plus original text and origin. Recommend suppressing only paths containing at least one strict edge; pure concurrent chains retain conflict eligibility. A direct concurrent allowance prevents suppression for that ordered endpoint pair, preserving the existing direct exception. Contradictory strict/concurrent paths and strict cycles are diagnostics. Direction matters: test both directions for a symmetric conflict, without automatically making prerequisite edges symmetric.

The treatment of AND/OR prerequisite alternatives remains a policy choice. For compatibility, referenced alternatives may continue to participate in the historical heuristic, explicitly labeled as such. A future “only necessarily prior” rule needs structured requisite expressions and must not be slipped into this cleanup. The schema retains original expression evidence so that decision does not require scraping again.

`conflict_explanations` exposes pair, contributing programs/requirements, original priorities, effective annotations, applied override IDs, requisite suppression reason, section counts, discounted priority, and final disposition. Query provenance through normalized rows rather than a large concatenated explanation string. An absent solver pair can mean ignored requirement, unoffered course, out-of-scope activity, alternative branches, prerequisite removal, discount exhaustion, or explicit suppression; these must remain distinguishable in the admin view.


Faculty requests and manual coordination
----------------------------------------

| Tables | Main fields and invariants |
| ------ | -------------------------- |
| `faculty`, `term_faculty`, `faculty_availability` | Stable identity, affiliation, term presence/submission state, weekday intervals, and baseline availability. Preserve absence versus present-with-no-submission versus submitted-empty. |
| `faculty_availability` | Weekly coverage after import-time subtraction. Future editors can change these ranges directly. |
| `faculty_requests` | `request_id PK, term_id, faculty_id, kind, stated_rank, display_order, enabled, reason, revision`; kinds form a closed domain. Current input uses a unique position per faculty request and derives dense soft ranks. |
| Typed request payload/target tables | Days-off desired count and representative days; even spread; same-room clustering; room minimization; gap/cluster threshold and direction; avoid-room/time targets; time-pattern group. One validated payload per request kind. |
| `shared_day_off_groups`, participants | Group ID, two faculty members, representative days, each participant's request ID/rank. Preserve reciprocal intent, one partner per faculty, and one effective scored shared rule. |

Keep the existing 50-minute cluster gap as an explicit policy value, with shared validation and no scattered defaults. Preserve exact section credits, the usual 50 contact minutes per credit, and existing named course exceptions as database course-policy records used by both the app and audit. Do not use contact time as the definition of credit value.

One request can expand to many effects, and multiple source requests can contribute to one effective condition. Export `request_effects` and `request_effect_sources` separately so duplicated tags do not multiply penalties and shared faculty do not lose ownership. Initial effect normalization must reproduce the current balanced loader's owner/section/rank/kind grouping, including overlapping targets; preserving more source information must not silently change multiplicity or entropy weights. A single request can contribute multiple concrete effects at its rank.

Entropy balancing is the sole faculty priority policy. Solver consumers receive its effective priorities.

`anti_conflict_rules(rule_id, term_id, single_activity_id, priority, reason)` and typed course/offering target tables preserve manual coordination input. Views expand target courses to scheduled activities, canonicalize cross-listings, and deduplicate targets. Export rule IDs, not groups implicitly keyed only by the single section. Each rule yields one satisfaction condition: the single activity uses the exact same time-slot ID as at least one target. Retain the existing rules and scoring multiplicity initially. Diagnose self-targets, empty active groups, and groups with no common available slot; do not silently erase a rule. An absent single activity makes a term rule inactive with an explanation.

Explicit same-course spreads use `activity_pair_rules(rule_id, term_id, activity_a, activity_b, priority, reason)`. They are not fictitious degree requirements. The existing CS 4995 special policy can be a named manual course-set pair rule or explicit program pair overrides, with provenance identifying the advising decision. Room capacity remains available for audits; introducing enrollment/capacity optimization is outside this input migration.


Solver-facing contract and processing ownership
-----------------------------------------------

Export versioned `solver_v1_*` relations for one term, scope, and input revision. SQLite views are not parameterized endpoints: the export service selects a concrete term/scope in a read transaction and materializes a consistent read-only snapshot if needed. A solver never reads across partially completed UI edits. Keep the normalized input database authoritative; derived snapshots are replaceable artifacts.

| Relation | Required output columns |
| -------- | ----------------------- |
| `metadata`, `activities`, `offering_activity_map` | Contract version, input revision, term, scope, policy versions; activity ID/name/credits; original offering/course aliases for display and traceability. Activities exist independently of their domains. |
| `rooms`, `time_slots`, `time_slot_overlaps` | IDs/names; weekdays, start minutes, duration; canonical overlap pairs including self-overlap. Half-open time intervals preserve adjacent nonoverlap. |
| `activity_rooms`, `activity_times`, `activity_faculty` | Deduplicated hard domains and assigned faculty. No preference rank overloaded into an allowed-option column. An explicit room requirement distinguishes roomless activity from an invalid empty room domain. |
| `conflicts`, `anticonflicts`, `anticonflict_members` | One unordered distinct activity pair with final priority; rule ID/single/priority and group rows. Conflict uniqueness uses `a < b`; logical symmetry is part of the contract. |
| `faculty_requests`, typed effect relations, effect sources | Stable request/effect IDs, owner, stated rank, concrete targets, representative days, threshold parameters, and shared group IDs. No inference of request identity from rank or kind. |

A separate `solver_v1_diagnostics` relation reports invalid empty time domains, invalid required-room domains, unresolved included references, impossible manual groups, and unsupported shapes. Publication fails for errors; inactive requests and nonintersecting soft targets remain visible with an explanation. Empty option sets must never be interpreted as “drop this section.” The existing intentional roomless case remains supported.

| Owner | Responsibility |
| ----- | -------------- |
| Importer / LLM | Fetch evidence, propose normalized facts/requirements, resolve identifiers, and expose ambiguities. No authoritative conflict expansion. |
| Write service | Typed API validation, revision checks, role ownership, transactions, import reconciliation, and diagnostic enforcement. The CLI and UI use this same service layer. |
| Database | Effective inputs, set membership, curriculum pair projection, override order, prerequisite paths, alternative counts, offering scope, cross-listing normalization, availability/domain intersection, concrete request targets, and explainability. |
| Shared solver preparation | Read and validate the contract, map stable IDs to dense indexes, calculate the existing combinatorial room target, run existing faculty entropy rebucketing, merge shared requests, and build dependency adjacency. Preserve source/effect IDs. |
| SAT/search engines | Encode or evaluate prepared criteria, optimize placements, and report violations. No catalog interpretation, curriculum tier policy, or section-count discounts. |

The combinatorial room-target calculation and entropy balancing are deliberate exceptions to SQL transformation. Keep them in one shared preparation module, not independently in two solver adapters. They already depend on complete option domains and local schedule evaluation. Do not attempt a recursive SQL set-cover algorithm merely to make the loader shorter. A later solver in another language can consume an exported prepared snapshot containing resolved targets and effective priorities, avoiding reimplementation of this preparation policy.

Proposed Rust boundaries: `read_solver_snapshot(path: &Path) -> Result<SolverSnapshot>`, `prepare_input(snapshot: SolverSnapshot, policy: FacultyPriorityPolicy) -> Result<PreparedInput>`, and `load_input(config: &InputConfig) -> Result<PreparedInput>`. `InputConfig` includes explicit source/snapshot path, term/scope, and faculty priority policy. Use newtypes for IDs, stated ranks, and effective priorities; use enum payloads matching typed effect relations. Keep dense vector indexes internal. Remove bundle-then-unbundle loading, but preserve the SAT/search criteria semantics.

`solver_runs` records input revision/snapshot identity, contract and policy versions, selected scope, and solver settings. Run-specific request/effect priority assignments and shared-group mappings are output records, never edits to faculty ranks. Saved placements and violation rows reference stable activity/effect IDs and the run; reports resolve the exact revision used, not today's mutable inputs. Retain a complete immutable input snapshot per run, or a content-addressed snapshot shared by runs using identical input, so a revision number alone is never the only history.


API and file migration plan
---------------------------

The database contract supports API endpoints without making raw table writes the public API. Use aggregate operations with typed payloads and expected revisions. Suggested service signatures are `import_catalog(source, expected_revision) -> ImportDiff`, `save_program(version_id, ProgramInput, expected_revision) -> Revision`, `save_faculty_input(term_id, faculty_id, FacultyInput, expected_revision) -> Revision`, `save_override(OverrideInput, expected_revision) -> Revision`, and `export_solver_input(term_id, scope, expected_revision) -> SolverSnapshot`. Reads return the same editable shapes plus derived previews; conflict explanation is a separate read operation. Stable request IDs survive reordering and editing.

Suggested HTTP resources are `/terms/{term}/faculty/{faculty}/input`, `/program-versions/{version}`, `/terms/{term}/overrides`, `/terms/{term}/conflicts`, and `/terms/{term}/solver-input`. Use revision/ETag preconditions for writes. Catalog imports and seeding are explicit administrator operations. Do not expose arbitrary SQL or let the LLM write solver-facing output rows.

### Implementation sequence

1. Capture compatibility fixtures from the current schema and Spring 2027 input. Add `Makefile` and `data/Makefile` targets for validation and snapshot generation. Replace destructive build behavior with an explicit one-time legacy importer and a separate derived export. `mostlyclean` removes intermediates; `clean` additionally removes disposable deployment outputs; neither removes the authoritative database, configuration, backups, or saved schedules.
2. Introduce durable identities, terms/revisions, evidence/correction records, and offering/activity normalization in incremental schema migrations. Import existing Python once, preserving all manual exceptions and current emitted conflict pairs. Retain legacy clique input tables as a temporary source format until program migration is verified. Switch API writes to the database before retiring Python persistence.
3. Add course-set and requirement tables, SQL projection stages, ignored-group annotations, explicit override tables, and explanation relations. Model Computing first, including Data Science track 5/7 behavior and local alternatives. Compare outputs before adding newly interpreted catalog requirements. Then validate Mathematics and Design examples; stage Engineering only with supported activity shapes.
4. Add stable faculty requests and typed payloads; migrate the app's typed submission, installer, persistence, and assignment integration to service transactions. Import exactly the historical evidence needed by the existing app and preserve its absent/no-input/input states. Export concrete effects with provenance and introduce the common snapshot loader/preparation boundary. SAT/search adapters receive the same prepared semantics.
5. Retire legacy views and Python-as-authority only after differential checks pass. Record intentional behavior changes separately: hard conflict survival is required; corequisite-only path suppression needs the explicit policy decision below. Update this document from proposed schema to implemented invariants as each stage lands, and align `data/AGENTS.md`, `src/AGENTS.md`, and `app/ARCHITECTURE.md` with the new lifecycle.

Primary affected files are `data/schema.sql`, `data/queries.py`, `data/build`, `data/scrape`, the legacy seed files, `src/input.rs`, and `src/faculty_preferences.rs`; app boundaries are `models.py`, `preferences.py`, `semester.py`, `tools.py`, and `scripts/install_semester.py`. New schema migration files, a typed input service, and contract/export modules should have narrow ownership. `src/sat_criteria.rs`, `src/score.rs`, and reporting need identity/adapter changes only where the new prepared representation requires them. Keep solver optimization logic unchanged.


Validation and decisions
------------------------

Validate formatting/lint/type checks before tests, through Makefile targets; Python changes pass `uv run ty check`, and Rust changes run fmt, Clippy, then affected tests. Documentation-only planning does not require rebuilding the application. Browser verification applies when editing the faculty UI, using headed Chrome when a display is available and a temporary profile that is closed afterward.

### Behavioral fixtures

| Boundary | Required cases |
| -------- | -------------- |
| Requirement projection | Core/core and core/elective tiers; choose-one course; choose-one bundle with internal pairs; choose-two tracks with distinct internal/cross tiers; ignored pool produces no pairs; repeated occurrence cannot globally cancel another contribution. |
| Catalog and scope | Credit pools with variable credits; overlapping requirements; wildcard exclusion and catalog revision diff; unowned intermediate prerequisite; unoffered courses do not change choice cardinality; multiple active program versions merge by minimum. |
| Overrides and discounts | Local suppression cannot erase another program; term and activity precedence; suppression with no existing pair; exact final soft override can restore a discounted pair; priority 0 survives prerequisites/counts/soft overrides; online alternatives count; same-course spread bypasses discount. |
| Requisites and cross-listings | Strict chains, direct concurrent allowance, prereqs of coreqs and coreqs of prereqs, pure-coreq chain, cycles, and alternative-edge policy; alias collapse produces no self-conflict or double count; original course identities survive discounts. |
| Faculty and solvers | Request round-trip identity, sparse positions and rejected ties, overlapping tags, team-teaching ownership, shared-day-off joint prefixes and single scoring, dense ranks and entropy balancing, empty domains, roomless activity, exact-slot anticonflicts, and matching SAT/search scores on fixed complete schedules. |

Transaction fixtures additionally cover failed save rollback, stale revision rejection, import idempotence, source deletion without loss of overrides, stable section IDs through renumbering, and concurrent UI edits during snapshot export. Verify exports are repeatable from the same revision and saved schedules remain interpretable after later edits. Compare canonical rows and per-priority scores, not solver-selected schedules: multiple equal-quality schedules are expected. Measure SQL query plans and timings before introducing materialized caches.

### Decisions still requiring policy review before implementation

Recommend changing requisite suppression to require at least one strict edge, while initially retaining the existing referenced-alternative heuristic. This prevents pure-corequisite-chain suppression without introducing a full enrollment-eligibility engine. Confirm this semantic change before implementing it; hard conflict survival is already established.

Recommend explicit manual exposure/cross-tier annotations, conservative pairing for the few included credit pools, and explicit ignore annotations for wide-open pools. The initial catalog import should be reviewed as a diff against current advising policy, not treated as permission to add every published requirement to scheduling pressure. Requirement semantics and priority policy remain separate so either can evolve without rewriting the other.


SAT preparation and ordering experiments
----------------------------------------

`--room-conflict-encoding proxy|direct` selects the intrinsic room overlap encoding. The default, `proxy`, creates one occupancy variable per eligible room and time slot. Selecting both assignments for any section forces the shared occupancy variable true. Binary clauses forbid occupancy of distinct overlapping slots in a room. Sections using the exact same room and slot still need four-literal placement clauses, with pairs already in hard conflict skipped. `direct` uses four-literal placement clauses for every overlapping slot pair, skipping pairs already in hard conflict. Both modes enforce the same schedule constraints.

`marmot sat` loads and balances input, converts it into priority-indexed SAT criteria, and validates starting hallpass counts. `src/sat_prep.rs::PreparedCnf::new` creates assignment variables, intrinsic assignment/room-conflict clauses, and all main criterion clauses once before the first probe. Criteria encode in ascending priority order. Each level records the end of its clause prefix, its last variable ID, and its ordered hallpass IDs. Faculty-day links therefore occur in the first prefix requiring them and remain available in every later prefix. Preparation includes criteria beyond a requested stopping level, so input/encoding errors there still fail initialization.

`--search linear|binary` selects the hallpass search, defaulting to binary. Linear starts at the configured minimum and increments until SAT. Binary probes the configured minimum first, or zero when unspecified, then narrows the inclusive range using midpoint probes. It retains the latest feasible schedule and reuses it when the bounds meet at its proven feasible ceiling. A configured minimum is a lower bound, so the result is certified only within that range. Priority 0 permits no hallpasses. Binary saves each feasible refinement, and both strategies save each completed priority.

Each search probe copies the prepared encoding, selects clauses and variable IDs through the probed level, removes later-priority hallpass/problem/day-variable metadata, and adds the per-priority hallpass budgets. No main criterion encoder runs during probing. Counter variables start after the selected prefix's last variable, and no later-priority clause is included. Zero budgets use negative unit clauses, budgets of one with at most 30 hallpasses use pairwise clauses, and other nontrivial budgets use the bounded totalizer. Room-count counters inside faculty criteria remain part of main preparation and retain their original ordering. Each probe still creates a fresh Kissat solver; learned clauses are not retained between probes.

Binary compares decoded scores with model-reported violations only after its bounds converge. Feasible speculative probes can contain unused hallpasses, so their model problem counts need not match actual placement scores.

`--totalizer-order default|shuffle|cluster` selects the cached priority-counter leaf order. The CLI defaults to `cluster`. The value `default` selects ascending creation and variable order. `shuffle` permutes individual hallpasses once per priority with a private RNG seeded by `--shuffle-seed` (default 0) plus the priority, using wrapping addition. The seed reproduces the permutation for a fixed creation sequence; existing unordered iteration elsewhere in clause/variable creation means it does not guarantee identical complete CNFs across processes. `cluster` maps each criterion to its distinct participating sections; faculty criteria include all their faculty's sections and shared requests include both owners. It preserves consecutive criterion runs with the same first participating section, including each criterion's hallpasses. Starting with the first run, it selects each next run by accumulated shared-section incidence against all selected runs, breaking ties by original run position. Repeated section occurrences across criteria contribute weight. Disconnected runs retain original order until a selected run connects to another. This policy applies at every priority. It changes only leaf ordering, not violation counts, priorities, or criterion semantics. `src/CLUSTERING.md` records the measured alternatives and cross-process variation.

`--stop-after-priority N` (0–49) optimizes only priorities through N, saving the usual schedule after each resolved nonempty level. The saved optimum prefix certifies only resolved levels; schedules retain their complete actual score, including unoptimized later preferences. A partial run's final comment remains `SAT generated: up to priority level N` for the last resolved level, rather than claiming completion. `--schedule-output all|problems|none` controls the final room/time grid and known-problem list, defaulting to `problems`. Progress and save messages remain visible in all modes.

`--kissat default|plain|race` selects how each probe is solved. The default uses `kissat_init` with its built-in defaults. Plain applies Kissat's plain configuration after initialization. Race runs both configurations on separate threads against the same prepared probe CNF. Each worker loads the clauses into its own native solver. The first SAT model or UNSAT result determines the probe result. The caller then sets the other solver's atomic stop flag and joins both workers before decoding the model or advancing the search. Cancellation is cooperative and a worker still loading clauses observes it when it enters the native solve. Interrupted solves produce no feasibility result.

Each probe records elapsed wall time around `Encoding::solve`, including solver setup/loading, model extraction, and any race cleanup. The measurement excludes CNF preparation and schedule decoding/saving. `--sat-timings` (default false, accepts a bare flag or explicit boolean) prints these records at the end, including probes preceding a returned solver/save error. Each line identifies the probed priority, criterion count at that priority, allowed hallpasses there, complete probe variable/clause counts, ordering method, seconds to two decimals, and SAT/UNSAT/ERROR result. Earlier priority budgets remain in the complete probe. Bounds using units, pairwise clauses, or no counting clauses still carry the selected ordering label even though no totalizer is needed.

For comparisons, use the same database snapshot, balancing policy, probe strategy, starting counts, and stopping level. Example: `cargo run --release -- sat --db-path /tmp/timetable-test.db --stop-after-priority 8 --schedule-output none --sat-timings --totalizer-order cluster`. Change only the ordering method for the first comparison; test multiple shuffle seeds separately. Runs save placements to the supplied database as usual. Small exhaustive placement tests compare all ordering methods and prefix budgets, check shared faculty-day links, and exercise a counter with a limit of 98.

Term server
===========

Build the server and remote solver with `cargo build --features server --bins`. Start `target/debug/marmot-server DATABASE LISTEN_ADDRESS` with a fresh database path for each term. Run `data/seed-server HOST:PORT` to submit the Spring 2027 declarations. The Python builders use an in-memory staging database. The server is the sole writer of the live SQLite file. Run `target/debug/marmot-solve http://HOST:PORT [sat | search SECONDS | dfs DEPTH]` to optimize the current placement.

The server checks complete logical before-values in one SQLite write transaction, expands renames against the same prospective state, and prepares the next Merkle snapshot before committing the record delta and operation receipt. Publication happens under the same write lock after SQLite commit. Root notifications are hints. A node request bound to a stale root asks the client to restart with the latest root. The database persists editable facts and assignments, while Rust recomputes prepared data and routes both sets into the Merkle tree. Solver-local vector indices arise only when converting prepared input for scoring or solving.

Every five minutes, the server rebuilds the snapshot from SQLite under the write lock. A mismatch produces a versioned protobuf capture in the database's sibling `.audit` directory containing both complete snapshots and their roots. The server publishes the rebuilt snapshot after writing the capture. Use `SnapshotAudit` in `proto/sync.proto` to inspect a capture.

The Spring 2027 parity check used the same source declarations for the legacy SQL preparation and the gRPC seed. Both produced 474 schedulable activities, 3,739 allowed section/time pairs, 1,682 allowed section/room pairs, 3,139 hard or soft section conflicts, and six anti-conflict pairs. Replaying a remote search placement through the legacy scorer matched the server's full 50-level score vector, including its unplaced activity. Prepared room penalties participate in both faculty room packing and back-to-back room preferences. A course-only conflict group leaves alternates of the same course independent unless an explicit section selector participates.

The same listener accepts native gRPC and gRPC-Web. The v1 Merkle hash is SHA-256 over the ASCII domain string `marmot-merkle-v1`, followed by a single node tag byte. Tag 0 adds the value byte length and the exact published value bytes. Tag 1 adds the child count, followed by each child's key byte length, key bytes, and 32-byte digest. Lengths and counts are unsigned 64-bit big-endian. Paths and child keys sort lexicographically by raw bytes. Leaf values are normalized `Record` protobuf encodings produced by the server. Clients verify the original bytes, so a decoder's field serialization order does not affect reconciliation. Bulk leaves sort by path and reconstructed snapshots use the same order.


Browser inspection client
=========================

The browser and Bun REPL share the public session in `client/index.ts`. Fetch carries binary gRPC-Web messages. The Rust WASM cache verifies each bulk snapshot and compares root-bound Merkle branches using the server's hash implementation. It keeps the prior tree until the replacement verifies. A stale branch root triggers bulk load. Stream notifications prompt a read of the current root, including after reconnect, so a delayed hint cannot roll back the client. Wire messages, cached tree leaves, and transport retries stay inside the client.

A verified replacement yields changed records to the TypeScript data projection and scope index. The session emits an update and refreshes inspection subscriptions after both are ready. An unchanged result creates no new view notification. Scope changes also refresh inspection subscriptions. The inspection API and provisional scope rules are documented alongside its UI and terminal workflows. [Client reference](client/README.md)


Input drafts
------------

The client captures one synchronized before-value per edited input, keeps a separate proposed value, and sends either a single edit or an explicit batch through Scheduling.Commit. Merkle reconciliation updates the base and reports stale drafts without modifying them. Explicit refresh copies the latest verified value into the draft's before-value. Plain commit uses the captured values, and rollback removes an entry without touching the base. The draft retains the request ID and payload when a transport failure makes the outcome uncertain. The browser and REPL use the same API and receive resulting input and preparation changes through the existing update stream. [Editing workflow and API](client/README.md#editing-inputs-in-the-repl)



Protocol-only solver and term imports
=====================================

`cargo build --features server --bins` builds `marmot-server` and the sole solver CLI, `marmot-solve`. Invoke the solver as `marmot-solve ENDPOINT COMMAND [options]`. It uses the original parser and engine option structs for SAT, generation, and DFS. The default search starts with warmup. `gen --id 0` starts from the active placement. DFS defaults to the active placement and repeats on improvement. The former SQLite solver executable is retired. The legacy loader remains available to compare fixtures.

`data/build HOST:PORT` forwards to the gRPC seed command. It uses local in-memory declaration staging and leaves live SQLite access to the server. Shared Rust converts the prepared snapshot to the scoring representation. Effective faculty ranks are published by the server after rebucketing, and the solver consumes those ranks during snapshot conversion.

The solver's `snapshot` command writes a Merkle-verified protobuf snapshot to stdout for report consumers. The `viewer` command uses the shared scorer on the same snapshot to write the room grid and its problems. The posted comparison and spreadsheet formatter read the active term via the snapshot command. The schedule posting script publishes viewer JavaScript.


An active placement can carry a solver comment and certified score prefix. The final RPC binds a prefix to the prepared objective and complete candidate assignments. The server publishes it only when those bindings and the projected score match and the candidate is fully placed. A later edit invalidates an obsolete certificate in the same transaction. An initial feasible probe at a positive hallpass hint leaves smaller bounds unproven, so the published prefix stops before that level. Preference preparation diagnostics can also prevent certification.

The Spring 2027 college research input under `data/` and the production Computing capture under `archive/spring2027/` are separate fixtures. The Computing fixture declares concrete hard time-slot exclusions. An explicit section time bypasses ordinary weekly availability, while an exact blocked slot still removes that option. Research builders that subtract a weekly time interval from base availability retain their existing interval behavior.

Parity verification for the protocol cutover
--------------------------------------------

*   On Fall 2026 Computing, the server and archive agree on 60 schedulable activities, 525 section/time options, 181 section/room options, 264 curriculum or faculty conflict pairs, and four anti-conflict pairs. The remote SAT run saved a complete placement with all score levels zero.
*   On Spring 2027 college research data, the SQL-loader comparison fixture and server agree on all 5,421 section/room and section/time options and the natural-key multiset of all 3,488 SAT criteria at their effective priorities. Replaying the same complete assignment yielded identical 50-level scores.
*   On the archived Spring 2027 Computing input, the reconstructed source rows matched the archive and the server prepared exactly the same 61 physical activities, 526 time options, 232 room options, and six anti-conflict pairs. The archive used an older rule that collapsed aliases to their representative before resolving curriculum pressure. The server preserves the original listing until after reductions and discounts. In this fixture that removes three priority-six CS 4600 conflicts with SE 1400-01 and changes three CS 4600 conflicts with SE 3200-01 from priority one to two. The old view also emitted three duplicate faculty interval criteria for an instructor with a Computing/Design cross-listing. The current pipeline counts those requests once, which also shifts nearby entropy buckets.
*   The Computing SAT run with `--min-hallpass 6:1` completed and saved all 61 activities. Its first priority-six probe was feasible, so its published certificate covers priorities zero through five. A separate run with no hint and `--stop-after-priority 6` proved a zero-violation bound through priority six and published that certificate. These runs used the archived Computing input. The earlier experiment reaching 95 violations at priority six was on the separate college research data.
*   With the server's database directory hidden in both client processes' mount namespaces, the gRPC importer seeded a fresh term and the solver saved a priority-zero result. The preference-rank display read the entropy report published by the server.
