Fall 2027 scheduling decisions
==============================

This handoff tracks the December 12, 2026 seed. See the [project roadmap](../TODO.md) for project-wide work. The seed is the final Fall 2026 university schedule carried forward as the Fall 2027 pre-draft. The importer filters to the college's prefixes and excludes administrative and off-site listings according to the current suffix rules. See [the import notes](README.md) for sources, commands, and override formats.

Regenerate the review from the repository root with the current working tree.

    data/seed-server --dry-run > /tmp/fall2027-plan.json

The JSON contains `issues` grouped by finding, the proposed input records, and the seed assignments eligible to apply. Use `data/audit` against a bootstrapped test server to review the resulting prepared snapshot.


Placement omissions
-------------------

Of 598 listings, 120 are unscheduled and seven are cross-list aliases. Of 471 independent meetings, 437 have placements. The planner withholds both endpoints of 20 overlapping pairs covering 34 distinct meetings (13 faculty only, five faculty and room, two room only). All required rooms are present.

The five listings below have no selected primary meeting and count as unscheduled. They fall outside the 34 unplaced meetings.


Meeting patterns and seed conflicts
-----------------------------------

Multi-pattern slots were deferred. Keep the current weekly slot and placement representation until there is agreement on how to model these cases:

| Listing                           | Argos meeting rows                                                                                                  | Decision needed                                                                              |
|-----------------------------------|---------------------------------------------------------------------------------------------------------------------|----------------------------------------------------------------------------------------------|
| `BTEC 2050-01`, `BTEC 2050-02`    | Both Tue 11:00–12:50 in SET 303. Other rows are Tue 09:00–09:50 and Tue 10:00–10:50 respectively, in the same room. | Confirm whether the common component is a single shared activity.                            |
| `BTEC 4800-01`                    | Mon/Wed 16:00–18:50 and Fri 14:00–16:50 in SET 312                                                                  | Verify both components and weekly contact hours.                                             |
| `CHEM 3100-01`                    | Mon/Tue/Wed 10:00–10:50 in SET 420 and Tue 16:00–18:50 in SNOW 103                                                  | Decide whether to model linked activities, rooms per meeting pattern, or an exact exception. |
| `GEO 3550-01`                     | Mon/Wed 11:00–11:50 and Wed 12:00–14:45 in SET 527                                                                  | Verify both components and review single-activity representation.                            |

The current report identifies 20 overlapping seed pairs. None is an A-versus-B pair. In particular, `CHEM 2315-01` overlaps `CHEM 4800R-07B` during B, so block support does not resolve it. Review the source dates, rooms, instructor rosters and possible shared meetings before overriding an overlap.

Borrowed rooms
--------------

The College of Education (COE), General Classroom Building (GCB) and Udvar-Hazy Building (UHB) accommodated these meetings late in the cycle after their primary users finished scheduling. Retain each Argos room and time together. No other time has been established as available to the college. The seven narrow-slot lints are expected. Keep the rooms out of general room tags. The [roadmap](../TODO.md#open-design-decisions) tracks alternatives for future scheduling.

Use the largest active Fall 2026 Argos section cap in each room as its provisional capacity. Actual room capacities remain unconfirmed.

| Room    | Affected meetings              | Highest section cap |
|---------|--------------------------------|--------------------:|
| COE 118 | SCI 4750-01                    |                  20 |
| GCB 320 | BIOL 2320-03si, BIOL 2320-05si |                  40 |
| GCB 322 | BIOL 2420-02si, BIOL 2420-05si |                  40 |
| UHB 242 | BIOL 2320-01si, BIOL 2320-06si |                  40 |


CourseLeaf and Argos review
---------------------------

The development seed has 623 courses, 585 Argos listings, 13 generated SI meetings and 437 placements. Of the Argos listings, 508 inherit credits, workload, contact hours, schedule type and classification together. Including delivery reduces that count to 209. Of 339 explicit delivery decisions, 235 fill missing values, 99 choose between allowed methods and five conflict. The other conflicts are BTEC 4060R-50 (schedule type) and ENGR 4880R-40 (zero workload).

Live client findings include 483 clarifications and seven overrides. Missing decisions include 39 contact-hour values, seven delivery methods and one classification. There are 22 weekly-minute mismatches and 47 nonstandard tag selections. Findings can overlap. The importer checks historical meetings. The client checks all eligible slots after preparation, so the counts differ.

The 483 clarifications span 371 listings. Missing course values account for 235 delivery methods (208 in person and 27 online) and 75 workloads (74 at zero credits and one at three credits). Choices account for 99 delivery methods (71 in person and 28 online), 63 credits (60 one-credit and three half-credit) and 11 weekly contact-hour values.


*   Confirm SUP for ENGR 4880R-40, V for five DES listings and E for two MATH 0900 listings. Until then the import report retains those codes and the corresponding field inherits. Argos supplies no classification. Only confirmed mappings can be inverted for a future export.
*   Review the 22 weekly-minute mismatches against the [time slot specification](../spec/time-slots.md). Check BIOL 3230R, the BTEC combined meetings, and the 180-minute CHEM 1215 meeting first.
*   Check mixed lecture/lab, SI, long and split meetings before expanding the rules. Keep credits, workload and contact hours independent. Review the five unresolved multiple-meeting groups from the seed report.


Faculty and curriculum
----------------------

-   Check instructor coverage against the supplemental rosters in `co-instructors.json`. This Argos export shows at most one distinct instructor per active CRN. The other campus report lists both instructors for `BIOL 5910-01` and `BIOL 6910-01`. Those two meetings stay separate. Confirm the instructor rosters before treating the placements and faculty conflicts as authoritative.
-   Resolve Patrick Schwab's affiliation tie between Engineering and Earth, Energy and Environmental Science. Resolve the conflicting Steven Sullivan identity shown on `MATH 1060-03`.
-   Review the carried-forward curriculum and Computing preference references. One conflict group, four anti-conflict rules, and 15 preference requests reference sections absent from this term. Their original declarations remain in the curated input.


Eligibility and numbering
-------------------------

-   Verify the current assumption that A/B classes double the weekly meeting minutes. The conflict rules can use the blocks independently of meeting duration rules.
-   Keep exact room eligibility until a room classification is agreed. Validate the single-room hints and the BIOL 2065 and GEO 1115 rules with their departments.
-   Confirm whether numbering `50–59` permits starts at 17:00 or 17:15. Twelve seed listings start then. Keep the evening bell-tag boundary at 18:00 unless the bell policy itself changes.
-   Expose the section-number checks for administrators. The seed report checks the online evidence for `40–49` and the meeting starts for `50–59`. The administration workflow should present mismatches for review and correction, including Argos session disagreement with an A/B suffix.


Time slot evidence
------------------

The December 12 dry run retains the original 430 assignments and adds seven borrowed-room placements. The 471 resolved physical meetings include 387 with semantic tags. The live audit checks prepared domains after faculty filtering. The importer reports 14 listings without tag rules, 37 without a covering tag and 26 weekly-minute mismatches before alias removal. Four mismatch rows are secondary listings.

| Band             | Meetings | Exact before | Exact now | Choices before | Choices now |
|------------------|---------:|-------------:|----------:|---------------:|------------:|
| Early            |       38 |           38 |        15 |             38 |         101 |
| Core             |      304 |           46 |        20 |          2,837 |       3,008 |
| Late             |       79 |           72 |        16 |             86 |         234 |
| Evening          |       19 |           17 |         2 |             25 |          66 |
| Friday spillover |       31 |           31 |        31 |             31 |          31 |
| Total            |      471 |          204 |        84 |          3,017 |       3,440 |

Choices count section and slot pairs. To check how many can move immediately, hold all other placements fixed and exclude alternatives overlapping the same room or any instructor in an intersecting term block. Of 288 placed core meetings, 236 have at least one alternative, up from 216. Across all 437 placements the corresponding counts are 306 and 223. This check ignores curriculum, preferences and other scoring constraints.

Seven exact core meetings use [borrowed rooms](#borrowed-rooms). The remaining 13 fall into four groups.

*   Keep GEO 1010-04H and SE 4930R-01 under the [confirmed exceptions](../spec/time-slots.md#confirmed-exceptions).
*   CHEM 4800R-01, -05 and -07B are individualized instruction without resolved contact hours. Check how these use Snow 204.
*   Review weekly totals for BTEC 1015R-01, 2020-01 and 2030-01, ENVS 2990R-01, GEOG 4140-01 and MECH 3700-01.
*   BTEC 3050-01 starts its lab at 13:30 in SET 303. IXD 2000-01 uses a pair of 150-minute studio meetings in Smith 114. Neither has sufficient evidence for a broader pattern.


SAT comparison
--------------

This historical December 12 comparison predates the seven borrowed-room placements. The scores and coverage bound below apply to the earlier seed only. Compare score vectors from priority 0 upwards. A reduction at the first differing level outweighs all later increases. The counts below describe the published seed and two isolated runs. Neither run replaces the historical assignments.

*   The first run reschedules the 430 meetings with historical placements and leaves the other 41 unplaced. This isolates the effect of moving the same meetings.
*   The second run chooses the largest feasible set of meetings with a separate weighted MaxSAT model. Each meeting with an eligible room or no room requirement gets at most one slot. Forbid simultaneous use of a room and overlaps on prepared hard conflict edges within intersecting term blocks. The single anti-conflict is soft. Weight placement by 500 plus one for an existing assignment, so one more placement dominates every tie-break. Then run Marmot SAT for that fixed set. This establishes maximum coverage. It does not compare curriculum costs across all equally large subsets.

Both isolated servers reported exactly the scores Marmot SAT proved through priority 49 for their respective sets of meetings.

| Metric                                | Seed | Same meetings | Maximum coverage |
|---------------------------------------|-----:|--------------:|-----------------:|
| Placed meetings                       |  430 |           430 |              458 |
| Unplaced meetings (P0)                |   41 |            41 |               13 |
| Curriculum conflicts (P1–9)           |  157 |            68 |               83 |
| Of those, P1                          |   39 |             8 |                9 |
| Of those, P6                          |   97 |            49 |               61 |
| Faculty violations (P10–49)           |   10 |            10 |               16 |
| First violated faculty priority       |   21 |            29 |               29 |
| Changed historical assignments        |    0 |           292 |              295 |

At fixed coverage, SAT removes 32 P1 conflicts and introduces one. ECE 2705-01 and PHYS 2220-01 each lose four P1 conflicts. P6 has the largest numerical change, with 72 conflicts removed and 24 introduced. Overall, curriculum conflicts fall by 57%. The first faculty violation moves from P21 to P29 as CS 4300-01 moves from TR 10:30 to TR 13:30.

The larger run keeps all 430 previously placed meetings and adds 28. This wins at P0 even with 15 more curriculum conflicts and six more faculty violations than the fixed-coverage run. Ten of its P6 conflicts involve newly placed meetings.

The earlier inputs forced thirteen omissions. Adding four rooms has since resolved seven of them. These five independent restrictions account for at least six more omissions. Other choices of omissions may work equally well. Review the assignments before considering cancellations.

| Constraint                                                                                                                         | Omitted in this run       |
|------------------------------------------------------------------------------------------------------------------------------------|---------------------------|
| BIOL 1610-01 uses all five mornings at 08:00. Its instructors overlap BIOL 3160-01 on Wednesday and BIOL 4910-01 on Monday.          | BIOL 1610-01              |
| CHEM 1210-01 and CHEM 4800R-02 share an instructor at 08:00.                                                                        | CHEM 4800R-02             |
| CHEM 4800R-04 meets at 15:00 every weekday, blocking every day option of CHEM 3515-03 and -04 for their shared instructor.            | CHEM 4800R-04             |
| SCI 4710-01, SCI 4730-01 and PHYS 2210-01 share an instructor at 13:00 Friday. At most one can meet.                                 | SCI 4710-01, SCI 4730-01 |
| SD 6100, 6110, 6400, 6450 and UXD 6180 need Smith 117 at 16:30 for 150 minutes. Only four weekday starts are available.              | UXD 6180-01               |

Check the co-instructor rosters and the individualized research meetings before changing bell eligibility. Smith 117 is a separate room availability issue. A second suitable room would remove the five-for-four restriction.


Inactive preferences
--------------------

The seed preserves 135 requests. Of these, 35 have no effective priority. The client shows 28 inactive request findings and eight unmatched target findings. Target findings count individual tags. Multiple tags can belong to one request.

Three spread requests, five room-switch requests, three room-count requests and ten interval requests became inactive under the structural checks. For example, Eric Pedersen teaches SE 4930R on TR and has two 16:30 sections that must take different weekdays. He can have at most two classes on any day. No two occupied days can differ by more than one. The long-cluster preference can still affect his schedule. Keep both requests editable.
