Time slot defaults and review
=============================

A tag states which weekly patterns a section may use. The catalog describes the course. Argos supplies one historical choice per resolved meeting. Neither source proves that another time works for a particular instructor. The client proposes defaults, the seed preserves the observed choice and lints identify decisions to review. Only the authored selectors and [preparation rules](processed.md) restrict the solver.

[bell.json](../data/bell.json) defines tag membership, ordered rules and room hints. [curated.json](../data/curated.json) also contains narrower tags for preferences. A preference for two 75-minute meetings over three 50-minute meetings makes sense within a broad section domain. Do not infer section eligibility from the set of preference tags.


Resolving a rule
----------------

1.  Resolve section decisions over CourseLeaf. Inherit a numeric range only when both endpoints agree. Keep credit hours, weekly contact hours and workload separate. Argos can supply a more specific choice or a conflicting value. Preserve the catalog comparison.
2.  Use schedule type and weekly contact hours. Additional conditions on course, credits and enrollment classification must all match. Apply the first match, placing specific rules ahead of general rules. SI uses its own hours, defaulting to one. Labs with and without credit share rules except at one hour.
3.  Compare weekly minutes with the rule, falling back to 50 times weekly contact hours. Leave expected minutes unknown when hours are missing. For A/B blocks double expected minutes, including for SI attached to a half-term primary. This is a working assumption. A slot contributes its duration times its number of meeting days.
4.  Return separate lists of alternatives for each band. Skip automatic tags for online delivery, registration aliases, half terms and Hurricane listings. Missing rules and empty bands give no recommendation. A minutes-only rule does not authorize movement.

The client uses the unique core option or an explicit core default when there are several. For a single named room with no room tags, a compatible room hint can resolve ambiguity. Leave other choices open. Apply the default on addition of a scheduled physical meeting only when both selector fields are omitted and the tag exists. Edits and explicit arrays, including empty arrays, retain the user's choice. The end user can select a different band or override any default.

The importer identifies the primary and any additional meetings. Keep reviewed split lecture and lab components at their historical times. Compare the section rule with the sum of all contact-bearing meetings across their possible weekly minute totals. Check any component with a separate bell rule independently, including SI. For each scheduled meeting choose the tag in its band that contains the historical slot. Never apply a default just because it has the same weekly minutes. A reviewed section override must contain the historical slot and preserve weekly minutes. Otherwise keep an uncovered meeting exact. A missing room or overlapping seed placement can withhold a placement without erasing the time evidence.

For [borrowed rooms](../data/fall2027-review.md#borrowed-rooms), keep only the historical room and exact slot before considering any time tags. Late allocations provide evidence for that pair alone. This term-specific import rule leaves the ordinary section model and new-section defaults unchanged.

Faculty availability initially covers core hours. For each noncore tag used in the seed, add its member windows to each assigned instructor. A section still needs its own selectors. Preparation intersects tag members with every instructor's availability. Explicit slots bypass ordinary windows. Blocked slots always win. The seed keeps the observed room, even when other rooms appear to have similar schedules.


Bands and patterns
------------------

Core starts at or after 09:00 and finishes by 16:30 Monday through Thursday or noon Friday. Early starts before 09:00. Evening starts at 18:00 or later. Late covers Monday through Thursday starts between core opening and 18:00 that finish after 16:30. This puts a 15:00–16:40 meeting in late. Friday spillover and weekend meetings have no automatic alternatives. Section numbering is a separate convention.

In core, favor the broad standard pattern. Outside core preserve start, length and meetings per week. Vary the weekday or weekday pair only. A single evening block and two short evening meetings are different choices. Use M, T, W, R and F for Monday through Friday.

| Schedule and contact hours               |   Minutes | Core choices and rationale                                                                               |
|------------------------------------------|----------:|----------------------------------------------------------------------------------------------------------|
| Lecture 1 or SI 1                        |        50 | Single meetings including Friday mornings                                                                |
| Lecture 2                                |       100 | Two 50-minute meetings on MW or TR                                                                       |
| Lecture 3                                |       150 | Default to the eleven standard MWF, MW and TR patterns. Separate MW mornings.                            |
| Lecture 4                                |       200 | MTWR hourly starts 09:00–14:00 or MW/TR at 13:00 for 100 minutes. Separate MTWF and MWRF mornings.       |
| Combined lecture/lab 4 with C-1          |       200 | Same standard core choices as lecture 4. All seven MATH 0900 meetings fit lecture patterns across bands. |
| Lecture 5                                |       250 | Five mornings at 09:00, 10:00 or 11:00                                                                   |
| No-credit lab 1                          |        50 | No core inference. MECH 1005 uses 08:00 and 16:30 around SET 226 lectures.                               |
| Half-credit lab 1 with C-11              |       110 | Even-hour starts. Seven MECH meetings across three courses support this choice.                          |
| Lab 2                                    |       110 | Separate even and odd hour starts                                                                        |
| Lab 3                                    |       170 | Separate 09:00/noon, 10:00/13:00 and 11:00 starts                                                        |
| Lab 4                                    |       220 | Two 110-minute meetings on MW or TR at even hours                                                        |
| Lab 6                                    |       340 | Two 170-minute meetings explain MECH 1150 and MTRN 3565. Keep actual days exact.                         |

The three-credit default preserves the standard bell pattern. The full university export has nine MW 09:00 and eleven MW 10:30 full-session 150-minute lecture rows. That supports a separate morning pair for GEO 1080 without introducing those starts across all standard lectures. The early pair uses MW or TR at 07:30. MWF at 08:00 stays exact. Twelve college lectures use a single 16:30 block. Their alternatives stay separate from MW/TR at 16:30.

For labs, maximize consecutive use of a specialized room by leaving ten minutes between blocks. Inspect the entire room week, including other courses. Favor repeated adjacent blocks over a lone start. Look for corroboration across days or courses. A recurring start plus the same duration and day structure can justify a missing weekday counterpart. Avoid inventing a new start to fill a gap. A Friday exception does not establish a general weekday pattern.

*   SET 214 runs BIOL 2425 on the odd hours from 09:00 through 17:00. SET 101 and SET 412 support even-hour core starts for 110 minutes. SET 101 also has a late 15:00 meeting.
*   SET 309 runs 08:00, 11:00, 14:00 and 17:00. Only 11:00 fits core. SET 407 and SET 409 run a different sequence anchored at 07:00. SET 308 has consecutive 09:00 and noon CHEM 3515 meetings followed by 15:00 and 18:00 blocks.
*   SET 404 has both 09:00/noon and 10:00/13:00 sequences. SET 410 mixes even and odd hours. Neither has a room default. Do not union all rhythms for an ambiguous lab.


Confirmed exceptions
--------------------

Keep these exceptions scoped to the evidence listed here. Revisit only when that evidence changes. A different schedule type or contact-hour value requires a fresh comparison.

*   The reviewed Hurricane Center policy keeps a plain numeric section with suffix H at its actual room and time. GEO 1010-04H at TR 09:45 in HURCTR 117 supplies no evidence for a campus bell tag.
*   The earlier Computing audit explicitly used 50 minutes for CS 4991R and 120 for SE 4930R. Argos confirms F 14:00 for 50 minutes and TR 15:00 for 60 minutes each. Keep these as exact weekly patterns with course-specific minute checks. CS 4480R already gets its prior 150 minutes from three contact hours.


Evidence under review
---------------------

*   BIOL 2065 uses two 90-minute meetings in all three sections in SET 304. The rule preserves each start and permits MW/TR counterparts for this course alone. This supersedes the historical lab list for planning. Confirm that the split is intentional for future terms.
*   GEO 1115 has four contact hours, a 170-minute Argos lab and three Saturday field trips in the catalog description. The historical lab list also gives 170 minutes. Use that weekly comparison only for GEO 1115 and keep the exact time. The calendar does not represent the trips.
*   BIOL 3230R explicitly requires six hours of dissection per week. The two Friday 170-minute meetings and the historical lab list account for only one block per section. Keep the discrepancy visible.
*   Only one term supports the room hints and the less frequent alternatives. Recheck them with new evidence. Keep unexplained singletons in the [term review](../data/fall2027-review.md), separate from confirmed exceptions.


Lints and verification
----------------------

Check authored selectors before faculty filtering. Use the actual tag memberships in the dataset. Check weekly minutes on the prepared domain. A section with one feasible time after availability filtering can still have an appropriate broad selector.

*   `section.narrow_slot_tag` identifies a strict subset of a recommended tag and names the covering alternative.
*   `section.mixed_slot_patterns` identifies selections individually covered by standard options but with no single shared option, including mixed lab start rhythms or bands.
*   `section.nonstandard_slot_tag` identifies an equivalent spelling or a selection outside the recommendations. An uncovered time gets no replacement suggestion.
*   `section.mixed_contact_times` identifies different weekly totals, even when expected minutes are unknown. `section.contact_time` also reports any known mismatch.
*   The importer reports unresolved mappings by listing before collapsing aliases. The dry run's `patterns` array contains one observation per physical meeting, including unplaced meetings. Group by room, course, schedule type, classification, credits and contact hours. Count distinct physical meetings when assessing evidence.

Run `data/seed-server --dry-run` and `make -C client check`. Check all tag members against their band and minutes, compare Python and TypeScript results, and verify every historical time remains in its domain. After import use `data/audit --all-departments --minimum-time-options 2` with the appropriate endpoint. Compare placements separately from eligibility.
