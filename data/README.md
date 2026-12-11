Fall 2027 seed
==============

`fall2027-seed.csv` is the actual final **Fall 2026** university schedule from Argos. The campus carries it forward as the **Fall 2027 pre-draft**. Departments and colleges revise it before submitting the first draft. The importer reads active listings whose subject appears in the college prefix map. Before inferring faculty, cross-lists, or meetings, it excludes listings with a `D`, `F`, `I`, `J`, `K`, `Q`, `S`, `V`, `X`, or `Z` anywhere in the trailing letter suffix.

Sources
-------

-   `curated.json` holds prefix ownership, departments, programs, curriculum rules, facilities, time slots and tags, and Computing faculty and their ordered preference requests. It was extracted from the previous college setup. Historical section selectors and faculty requests remain in the curated file. The planner reports any it cannot attach to this term.
-   `courseleaf/` contains the captured course records, offline extractor, requisite projection, and reviewed scheduling interpretations. The planner builds the course graph directly from these records.
-   `bell.json` holds canonical time tags and their rules. Preference and specialized tags stay in `curated.json`.
-   `overrides.json` holds reviewed faculty affiliations and names by Argos employee ID, cross-list primaries by sorted comma-separated section codes, SI primaries by section code and slot, catalog field patches, Argos room name corrections, section-specific time tags, and reviewed placement omissions. Add newly confirmed facilities in `curated.json`.

Time eligibility
----------------

A canonical rule maps course type, delivery, and credits to weekly contact minutes and a tag for the seed's time band. Rules can apply to a specified list of courses. Put a specific rule before a general rule when both cover the same seed. All tag members must match the rule's contact minutes and band. The actual Argos meeting must be in the chosen tag.

Core runs 09:00–16:30 Monday through Thursday and 09:00–12:00 Friday. Early meetings use their exact slot. Late and evening each have separate tags. Friday afternoon outside the core boundary, weekends, and unmapped patterns use exact slots until a reviewed exception expands them. The initial three-credit lecture tags follow the standard 150-minute bell schedule. The initial four-credit tag uses observed four-day, 50-minute patterns aligned to bell starts. The one-credit tag includes Friday buddy slots and observed single-day starts for 50-minute meetings and supplementary instruction. The first in-person lab tags use observed 110-, 170-, and 220-minute weekly patterns. The two-hour lab starts distinguish even from odd hours. Three-hour blocks use separate 09:00/noon and 10:00/13:00 rhythms.

Use the issue report to develop lab, studio, and other patterns. Review recurring sections and shared rooms together, then add distinct tags for patterns such as hourly and half-hourly starts, two-hour lab sequences, or a specialized room's lecture/lab pairing. Prefer repeating patterns, complementary room use, and fewer overlaps with standard three-credit slots. Encode reviewed weekly minutes and membership in the rules. Use exact times for individual exceptions.

Preparation
-----------

The planner restores the leading zero in Argos course numbers MATH 900 and MATH 980 before building course and section codes. CourseLeaf excludes deactivation proposals and BIOL 2035, and excludes older courses absent from their subject course-listing page unless edited on or after July 1, 2026. It applies the Fall 2027 CourseLeaf renumbering of CHEM 1150 and CHEM 1155 to CHEM 1130 and CHEM 1135 in the catalog, requisite links, Argos listings and reviewed lab format. It also updates the catalog code for Modern Physics II from PHYS 2720 to PHYS 3120.

Faculty use Argos employee IDs for grouping. Affiliation comes from a curated record or override where present, then from the department owning the most distinct sections. The initial name overrides reconcile Computing names with Argos identities using the campus email and name variants in the export. Ambiguous faculty are reported. A co-located pair or group with a shared Argos cross-list identifier can become one physical meeting. A single instructor's affiliation resolves the primary when exactly one listing matches it. Reviewed primary listings are in `overrides.json`. Keep `BIOL 5910-01` and `BIOL 6910-01` as separate meetings even though Argos supplies a shared cross-list ID. The main Argos export contains at most one distinct instructor per active CRN. `co-instructors.json` adds the other instructors from multi-instructor Fall 2026 class lookup entries, keyed by CRN. Names use the seed’s faculty names where available. New names inherit the section’s department. After resolving cross-list primaries, the planner adds co-instructors to the roster of the primary meeting. The report lists groups that still need a primary. Independent overlapping room or instructor assignments also appear in the report.

Repeat rows for the same listing are grouped by meeting. When the instructor roster agrees across meetings, a unique credit-to-minutes match identifies the primary. Additional meetings become faculty-free SI sections with the `si` suffix, zero awarded credits and one-credit eligibility. The server creates hard conflicts between SI and the primary. The planner reports uncertain primary assignments and excludes disputed or overlapping seed placements. A known seeded room is the section's only room choice. A numeric section identifier followed by plain `H` denotes the Hurricane Center. Those sections keep the exact Argos room and time. Seeded faculty availability assumes core hours. A section with a late, evening, or other reviewed outside-core tag adds that tag's windows for its instructors. This lets preparation retain the imported tag choices.

Section numbering audit
-----------------------

Normal numbering starts at `01`. Review `40–49` listings against the Argos online campus and delivery codes and flag listings with meeting times. Review `50–59` listings for evening starts. The seed report lists starts from 17:00 through 17:59 separately so administrators can confirm the policy for those hours. Listings with earlier or missing starts go into the exceptions category, and 18:00 or later passes. Keep section numbering checks separate from the bell tag boundaries.

The active college rows in the Fall 2026 Argos export contain the following suffixes. Counts are distinct listings, including the administrative rows excluded from import. Treat unconfirmed meanings as audit findings.

| Suffix | Count | Observation |
|--------|------:|-------------|
| `A`    |     3 | Session `6`, building `ONLINE`, no meeting time |
| `AZ`   |    11 | Budget `SD`, cross-listed, 0–5 seats. Excluded. |
| `B`    |     6 | Session `7`, three `ONLINE`, one `SET 303`, one `SNOW 204`, one blank |
| `DZ`   |    24 | Budget `SD`, cross-listed, 0–1 seats. Excluded. |
| `FQ`   |     2 | Budget `SD`, timed in-person meetings at campuses `C52` and `C58`, blank buildings and rooms. Excluded. |
| `H`    |     1 | Hurricane Center, `HURCTR 117`. Exact room and time. |
| `HV`   |     1 | Budget `BC`, linked to the `H` listing. Excluded. |
| `I`    |    10 | Online sections in the 40s, building `ONLINE`, full-term session `1`. Two link to same-course numeric sections. Excluded. |
| `J`    |   111 | Budget `SF`, sessions `CE` or `Y`, no times. Includes `8xJ` and letter-prefixed identifiers.. Excluded. |
| `KV`   |     1 | Budget `BC`, session `CE`, campus `C08`, no time. Has 40 seats and no cross-list ID.. Excluded. |
| `Q`    |     1 | Budget `SD`, one-seat online listing linked to the same course's `40` and `40V` sections. Excluded. |
| `S`    |    60 | Budget `BC`, administrative concurrent enrollment. Excluded. |
| `SJ`   |    18 | Budget `SF`, session `1`, all timed at `AIP` or `TECH`. Excluded. |
| `V`    |    81 | Budget `BC`, administrative concurrent enrollment. Excluded. |
| `X`    |     2 | Budget `SF`, session `CE`, campuses `C02` and `C13`, no times. Excluded. |
| `ZQ`   |     3 | Budget `SD`, campus `C53`, timed delivery code `V`, blank buildings and rooms. Excluded. |

Read suffix letters in context. The `S` in `SJ` and the `V` in `KV` occur on full-size listings, so those codes need different evidence from standalone `S` and `V`. Budget `SD` appears on both small seat allocations and full-size off-site listings. Budget `SF` identifies the `J`, `SJ`, and `X` cohorts in this export. Check session, campus, scheduled meetings, seat capacity, and same-course cross-list partners together before adding exclusions. `I` is always 0–1 seats in this export, including eight zero-capacity rows without cross-list IDs. `Q` has one seat and a plain-numbered online partner.

Full-term and half-term blocks
-----------------------------

Standalone `A` denotes the first half and standalone `B` denotes the second. Argos uses session `6` for the three A listings and session `7` for the six B listings in scope. Preparation derives the block from the canonical section code and the importer reports disagreement with the Argos session. Opposite blocks can reuse the same weekly resources, and a full-term meeting can conflict with either block. Twice the usual weekly contact minutes remains a working assumption. See [the review handoff](../TODO.md).

Run
---

    data/seed-server --dry-run > /tmp/fall2027-plan.json
    make -C client wasm
    data/seed-server --apply http://127.0.0.1:50051

The dry run emits editable records, eligible seed placement candidates, and grouped review issues without opening a server connection. Bootstrap the destination as `Fall 2027`. Set `MARMOT_ACCOUNT` and `MARMOT_PASSWORD_FILE` for apply. The importer stages all input records through the client and commits one authenticated input batch. The server prepares that batch once. The importer then reviews and commits the seed placement against the published inputs. Repeating the same import reuses existing records. During development, rebuild when changing inputs in a way that removes old keys or placements. After the final rebuild, make corrections through the UI and stop running the importer against that database.

`data/audit` reads the verified server snapshot for further review.
