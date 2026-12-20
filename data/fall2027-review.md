Fall 2027 scheduling decisions
==============================

**Seed preparation complete.** The December 12, 2026 seed is frozen for department review. Chairs will review the remaining exceptions case by case. See the [project roadmap](../TODO.md) for project-wide work. The seed is the final Fall 2026 university schedule carried forward as the Fall 2027 pre-draft. The importer filters to the college's prefixes and excludes administrative and off-site listings according to the current suffix rules. See [the import notes](README.md) for sources, commands, and override formats.

The importer captures Fall 2026 enrollment for all 585 retained listings, including 39 zeros. The report was generated after waitlists resolved, so its zeros cannot measure unmet demand. The December 15 development rebuild uses these counts. No department room restrictions or student groups were inferred from historical scheduling.

Regenerate the review from the repository root with the current working tree.

    data/seed-server --dry-run > /tmp/fall2027-plan.json

The JSON contains `issues` grouped by finding, the proposed input records, and the seed assignments eligible to apply. Use `data/audit` against a bootstrapped test server to review the resulting prepared snapshot.


Cedar migration inventory
-------------------------

The December 19, 2026 private backup passed SQLite integrity and foreign key checks at storage version 3 and authorization schema 8. The [inventory](../deploy/authority-inventory.sql) found 585 sections, 571 teaching edges, 475 meetings, 481 memberships and 453 placements. No section differs from its course department. No duplicate participation pairs, scheduling grants or restrictions were present. Both college administrators and 162 account self-service bindings were present.

The private storage 17 rehearsal preserved 453 placements and 22 absences, and bound every saved placement to a stable ID. It produced 488 stable member IDs, 11 join IDs, 24 join memberships and 581 teaching assignments.

The shared SD 6110-01 and UXD 6180-01 meeting currently has Computing as its scheduling department. Preserve that manager. Convert all seven registration aliases to ordinary sections with exact meeting joins and retain their [cross-listing designation](../spec/meetings.md#cross-listings-target) for schedule submission. Copy the teaching roster and set the former aliases’ section workload to zero. Keep the original allocation on the former primary. Map the priority 5 CS 1030-01 anti-conflict targeting CS 1400 to program `Computer Science` and local name `CS 1030 and CS 1400 overlap`.


Faculty workload review
-----------------------

The Fall 2027 seed preserves Argos name components and appointment codes for 155 of 159 faculty. Verify 65 minimums of 12 credits and 21 of 15. The 69 adjuncts have no seeded minimum. Four faculty lack an Argos position. Review Cameron Jeffrey Carroll, Curt B Walker, Yu-Chien Liu and Luke Stocking. No maximums or non-teaching releases are seeded. Chairs should enter releases before reviewing below-minimum findings.


Placement omissions
-------------------

### Fall 2026 reproduction

Require all historical rooms and times simultaneously. Resolve sharing, attendance and exceptions from campus evidence. A different eligible placement cannot resolve a historical discrepancy.

Of 585 registrations, 115 have no scheduled meeting. Seven former aliases now carry independent rosters and zero workload across five cross-listings. The converted data has 581 teaching assignments and 488 memberships. The 18 additional meetings include 13 SI meetings. Six pairs share one component each. All split registrations have complete placements. Of 475 physical meetings, 453 have placements. The planner withholds both endpoints of 14 overlapping pairs covering 22 distinct meetings (12 faculty only, one faculty and room, one room only). All required rooms are present.

All 475 historical placements are individually eligible. The 453 deployed assignments match their historical rooms and times. At most 465 can coexist unchanged under current rules. The minimum set touching every conflicting pair has ten meetings. Withholding both endpoints avoids choosing winners. The remaining discrepancies document where the model needs input from chairs.

| Historical collisions                                      | Pairs | Evidence to verify                                              |
|------------------------------------------------------------|------:|-----------------------------------------------------------------|
| BIOL 1610 with BIOL 3160 and 4910                           |     2 | Which instructors actually attend each 08:00 meeting             |
| CHEM 4800R-02, -03, -04, -06 and -07B with lectures or labs |     6 | Actual attendance requirements for daily research bookings       |
| SCI 4710 and 4730 with each other, PHYS 2210 and ECE 3735   |     4 | Friday teaching duties and actual meeting dates                  |
| BIOL 3030 and ENVS 2990R in SET 524                         |     1 | Tuesday 15:00 room sharing or differing dates                    |
| BIOL 4310 and BIOL 6910 in SET 501                          |     1 | Tuesday 13:30 room sharing, common instructor and meeting dates  |

The two room collisions require more than faculty exceptions. Preserve the original evidence until the department explains the overlaps.


### Fall 2027 flexibility

Treat inferred tags as proposed scheduling options. Verify that they retain the historical room and time and review the evidence for alternatives independently of the reproduction check.

A full-college SAT run on the frozen seed automatically falls back to [maximum coverage](../spec/solver.md#automatic-infeasibility-diagnosis). Marmot verified 470 of 475 with flexible times and 465 of 475 in an isolated draft restricted to the original times. Both candidates passed review and were discarded. The fallback gives no preference to keeping historical assignments.

A separate weighted MaxSAT check of the prepared snapshot maximized placed meetings using eligible slots, exclusive rooms, term blocks and all hard conflicts. The only anti-conflict is soft. Every room-required meeting has one room option. The check preferred keeping existing placements, then historical times. It did not optimize curriculum or preferences. Marmot accepted both candidates in placement review. Neither candidate was saved.

*   Holding all 453 assignments fixed allows 469 placements. The 16 additions include 12 historical times and four changed times. BIOL 3030-01 and BIOL 6910-01 can move away from ENVS 2990R-01 and BIOL 4310-01 respectively. CHEM 1210-03 and CHEM 1225-02 can move away from CHEM 4800R-06 and -03.
*   Moving CHEM 2315-05 in SET 404 from Wednesday noon to Friday 09:00 lets CHEM 2315-01 take Wednesday noon, avoiding CHEM 4800R-07B. This adds a 17th meeting and reaches the maximum of 470. The 115 registrations with no scheduled meeting stay outside that count.

The four independent constraints below force at least five omissions even with all placements movable. Which meeting to omit can vary.

| Meetings                                          | Obstacle                                                                                                    | Minimum omitted |
|---------------------------------------------------|-------------------------------------------------------------------------------------------------------------|----------------:|
| BIOL 1610-01, 3160-01 and 4910-01                 | Daily 08:00 course lists nine instructors, including Wednesday and Monday instructors of the other two.      |               1 |
| CHEM 1210-01 and 4800R-02                         | Wendy Schatzberg has both at 08:00 Monday through Thursday.                                                  |               1 |
| CHEM 3515-03, 3515-04 and 4800R-04                | Jennifer Meyer's daily 15:00 research booking covers every permitted lab start.                              |               1 |
| SCI 4710-01, 4730-01 and PHYS 2210-01             | Samuel Tobler appears on all three at 13:00 Friday. SCI 4730 also overlaps Bing Jiang's ECE 3735 at 15:00. |               2 |

Review actual faculty attendance for team-taught courses and research bookings. These changes need departmental input.


Meeting patterns and seed conflicts
-----------------------------------

The [multiple-meeting model](../spec/input.md#multiple-meetings-per-section) keeps one weekly slot per physical activity. The seed has 585 registrations, 481 memberships and 475 physical meetings. The following seed relationships still need review.

| Listing                        | Argos meeting rows                                                                                                  | Decision needed                                                   |
|--------------------------------|---------------------------------------------------------------------------------------------------------------------|-------------------------------------------------------------------|
| `BTEC 2050-01`, `BTEC 2050-02` | Both Tue 11:00–12:50 in SET 303. Other rows are Tue 09:00–09:50 and Tue 10:00–10:50 respectively, in the same room. | Review provisional sharing of the 11:00 component.               |
| `BTEC 4800-01`                 | Mon/Wed 16:00–18:50 and Fri 14:00–16:50 in SET 312                                                                  | Verify both components and weekly contact hours.                  |
| `CHEM 3100-01`                 | Mon/Tue/Wed 10:00–10:50 in SET 420 and Tue 16:00–18:50 in SNOW 103                                                  | Confirm the two required components and their room restrictions.  |
| `GEO 3550-01`                  | Mon/Wed 11:00–11:50 and Wed 12:00–14:45 in SET 527                                                                  | Verify both components and weekly contact hours.                  |

The ten Argos rows represent nine physical activities under the provisional BTEC 2050 decision. Each listing has one historical CRN across its two rows. All ten rows have placements.

All five listings inherit a combined lecture/lab format. Summing the observed minutes still leaves differences from current bell rules.

| Listing      | Historical CRN | Weekly minutes  | Expected |
|--------------|----------------|----------------:|---------:|
| BTEC 2050-01 | 42068          |  50 + 110 = 160 |      200 |
| BTEC 2050-02 | 42069          |  50 + 110 = 160 |      200 |
| BTEC 4800-01 | 43647          | 340 + 170 = 510 |      450 |
| CHEM 3100-01 | 43461          | 150 + 170 = 320 |      300 |
| GEO 3550-01  | 43534          | 100 + 165 = 265 |      300 |

The Biological Sciences chair will make final determinations at rollout. The provisional seed keeps each registration, workload and curriculum choice independent.

*   BTEC 2050-01 and -02 keep separate 09:00 and 10:00 meetings and share the 11:00 meeting through `BTEC 2050-01.2`. Both list the same two instructors. Six seats each fit SET 303's 12 seats. Verify the workload allocation.
*   BIOL 2320-01/06, -02/09, -03/05 and BIOL 2420-02/05 share each pair's lecture and retain separate SI meetings. Assume both Jennifer Ciaccio and Scott Griffin attend the first shared lecture because the supplemented rosters differ. The two COE 121 pairs each total 66 seats against 60. The SET 301 pair totals 66 against 65. Keep the original caps and review all three capacity warnings. Eleven of the 13 registrations with SI have explicit SI text in the source message. Confirm BIOL 2320-02 and BIOL 2420-02 separately.

SD 6110-01 owns the provisional shared meeting with UXD 6180-01 on Mondays 16:30–19:00 in Smith 117. Both instructors attend. Ryan Day retains three workload credits for SD and Andrew Wilson retains three for UXD. Argos has no cross-list ID. Wilson taught [SD 6110 in Fall 2025](../archive/fall2025/data/computing.py#L174) in the same room and slot. Review the combined caps of 38 and 20 against 38 seats. Fall 2026 enrollment was three and five respectively.

Eric Pedersen has an approved [pair exception](../spec/meetings.md#faculty-commitments) for SE 4990-01 and UXD 6650-01. Both are placed Thursday 16:30–19:00 in Smith 112 and Smith 116 respectively. Exclude SE 4990-01 from his preference accounting even when they move apart. Retain both bookings for workload, room use and all other faculty conflicts.

None of the remaining 14 overlapping pairs is an A-versus-B pair. In particular, `CHEM 2315-01` overlaps `CHEM 4800R-07B` during B, so block support does not resolve it. Review the source dates, rooms, instructor rosters and possible shared meetings before overriding an overlap.

Borrowed rooms
--------------

The College of Education (COE), General Classroom Building (GCB) and Udvar-Hazy Building (UHB) accommodated these meetings late in the cycle after their primary users finished scheduling. Retain each Argos room and time together. No other time has been established as available to the college. The seven narrow-slot lints are expected. Keep the rooms out of general room tags. The [roadmap](../TODO.md#open-design-decisions) tracks alternatives for future scheduling.

Use the largest active Fall 2026 Argos section cap in each room as its provisional capacity. Actual room capacities remain unconfirmed.

| Room    | Affected meetings              | Highest section cap |
|---------|--------------------------------|--------------------:|
| COE 118 | SCI 4750-01                    |                  20 |
| GCB 320 | BIOL 2320-03.2, BIOL 2320-05.2 |                  40 |
| GCB 322 | BIOL 2420-02.2, BIOL 2420-05.2 |                  40 |
| UHB 242 | BIOL 2320-01.2, BIOL 2320-06.2 |                  40 |


CourseLeaf and Argos review
---------------------------

The development seed has 623 courses, 585 Argos listings, 18 additional meetings and 453 placements. Of the Argos listings, 508 inherit credits, workload, contact hours, schedule type and classification together. Including delivery reduces that count to 209. Of 339 explicit delivery decisions, 235 fill missing values, 99 choose between allowed methods and five conflict. The other conflicts are BTEC 4060R-50 (schedule type) and ENGR 4880R-40 (zero workload).

Live client findings include 483 clarifications and seven overrides. Missing decisions include 39 contact-hour values, seven delivery methods and one classification. There are 27 weekly-minute mismatches and 47 nonstandard tag selections. Findings can overlap. The importer checks historical meetings. The client checks all eligible slots after preparation, so the counts differ.

The 483 clarifications span 371 listings. Missing course values account for 235 delivery methods (208 in person and 27 online) and 75 workloads (74 at zero credits and one at three credits). Choices account for 99 delivery methods (71 in person and 28 online), 63 credits (60 one-credit and three half-credit) and 11 weekly contact-hour values.


*   Confirm SUP for ENGR 4880R-40, V for five DES listings and E for two MATH 0900 listings. Until then the import report retains those codes and the corresponding field inherits. Argos supplies no classification. Only confirmed mappings can be inverted for a future export.
*   Review the 27 weekly-minute mismatches against the [time slot specification](../spec/time-slots.md). Check BIOL 3230R, the BTEC combined meetings, and the 180-minute CHEM 1215 meeting first.
*   Check mixed lecture/lab, SI, long and split meetings before expanding the rules. Keep credits, workload and contact hours independent. Review the five combined minute discrepancies above.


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

The current seed has 382 meetings with semantic tags and 93 with exact times. The nine split lecture/lab components keep six core, two late and one Friday spillover meeting exact. The importer reports 14 listings without tag rules, 37 without a covering tag and 31 weekly-minute mismatches before alias removal. Four mismatch rows are secondary listings.

The historical December 12 comparison below includes the seven borrowed-room placements and predates the ten additional lecture/lab rows. Its option counts and immediate moves apply to those 471 meetings.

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

This historical December 12 comparison predates both the seven borrowed-room placements and the split lecture/lab import. The scores and coverage bound below apply to the earlier seed only. Compare score vectors from priority 0 upwards. A reduction at the first differing level outweighs all later increases. The counts below describe the published seed and two isolated runs. Neither run replaces the historical assignments.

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

The earlier inputs forced thirteen omissions. Adding four rooms resolved seven of them. The [current coverage check](#placement-omissions) confirms five remaining omissions after sharing SD 6110 and UXD 6180. The omissions below belong to the historical run.

| Constraint                                                                                                                         | Omitted in this run       |
|------------------------------------------------------------------------------------------------------------------------------------|---------------------------|
| BIOL 1610-01 uses all five mornings at 08:00. Its instructors overlap BIOL 3160-01 on Wednesday and BIOL 4910-01 on Monday.          | BIOL 1610-01              |
| CHEM 1210-01 and CHEM 4800R-02 share an instructor at 08:00.                                                                        | CHEM 4800R-02             |
| CHEM 4800R-04 meets at 15:00 every weekday, blocking every day option of CHEM 3515-03 and -04 for their shared instructor.            | CHEM 4800R-04             |
| SCI 4710-01, SCI 4730-01 and PHYS 2210-01 share an instructor at 13:00 Friday. At most one can meet.                                 | SCI 4710-01, SCI 4730-01 |
| SD 6100, 6110, 6400, 6450 and UXD 6180 need Smith 117 at 16:30 for 150 minutes. Only four weekday starts are available.              | UXD 6180-01               |

Inactive preferences
--------------------

The seed preserves 135 requests. Of these, 37 have no effective priority. The client shows 27 inactive request findings and 11 unmatched target findings. Target findings count individual tags. Multiple tags can belong to one request.

Three spread requests, five room-switch requests, three room-count requests and ten interval requests became inactive under the structural checks. For example, Eric Pedersen's preference roster includes SE 4930R-01 on TR and UXD 6650-01 on one weekday at 16:30. SE 4990-01 is excluded. At most two classes count on any day. The long-cluster preference can still affect his schedule. Keep both requests editable.
