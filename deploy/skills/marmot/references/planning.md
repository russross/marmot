Catalog and Department Objectives
=================================

Department Objectives edits the same term used by the timetable. A chair decides what to offer, how many listings to create and who teaches each one. Preserve a distinction between planning signals, registered offerings and actual placements.

| Screen value                   | Record and behavior |
|--------------------------------|---------------------|
| Offer this course              | Optional course `planned`. Null means undecided. False leaves all existing listings intact. |
| Requested sections             | Course `requested_sections`. Count actual listings by course, including unscheduled and cross-listed registrations. |
| Possible teachers              | Course `faculty_pool`, an unordered list of faculty names. Empty expresses no pool restriction. |
| Participating faculty          | Faculty `planned`. False triggers an advisory finding when assigned. |
| Teaching assignments           | Section `faculty`. Edit the roster after an explicit chair decision. |
| Demand last year               | Section `historical_enrollment` and `enrollment_term`. Display together. Both null means unknown. |
| Current registration limits    | Section `seats_capacity` and `waitlist_capacity`. Zero is a real value. |
| Curriculum choice count        | Course `section_count_override` affects scoring. Keep separate from requested sections. |

Planning mismatches appear in `course.section_count`, `course.unplanned`, `section.unplanned_faculty` and `section.outside_pool`. A planned or rotating course without listings can produce `course.missing_offering`. These findings never select instructors, create or remove sections, change time options or prevent a solve. Avoid using a plan toggle as a delete gesture.

When increasing a count, offer a separate reviewed creation step. Show the proposed codes, rosters, registration parameters, meeting choices and any remaining decisions. Use `addSection` for each confirmed listing and submit their writes together. When decreasing a count, have the chair choose actual registrations to remove and review shared meetings, curriculum references, preferences and placement consequences. A requested count can remain different during planning.

Course decisions
----------------

An authored course has a code, owning department and title. Keep existing natural codes, including leading zeros and suffix letters. Preserve prerequisite and corequisite lists, short title, description, required-course status and rotation data. Rotation details distinguish each season's every, even and odd years, such as `fall_even`. A hiatus and a blank response differ. Required-course metadata does not establish a program conflict.

For an editor, call `sectionDetails(section, course)` on raw values. Display the effective credits, weekly contact hours, workload, schedule type, enrollment classification, delivery and expected minutes as hints. Null on the section restores inheritance. Equal numeric course bounds give a fixed value. Variable ranges need a section choice. A course permitting `in_person_and_online` needs a concrete section delivery choice. Preserve normalized schedule names and classification codes. Never infer workload or credits from each other or from clock time.

Historical enrollment is a past headcount, never a live fill percentage. The Fall 2027 seed uses Fall 2026 observations. Resolved waitlists supply no demand measure. Repeated meeting rows must not multiply a registration's count. Keep room capacity, seat capacity and demand distinct. A new listing has no historical evidence by default.
