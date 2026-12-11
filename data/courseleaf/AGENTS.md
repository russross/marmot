CourseLeaf capture and import
=============================

The XML files are the preserved source capture. `./extract` emits the offline extracted records and `./extract --import` applies the Fall 2027 selection. The seed planner reads the capture directly and invokes `./project-requisites` to build the graph. The projection exits with an error if a selected field or reference requires review. `./extract | ./check-requisites` and its `--corequisites` option inventory syntax separately.

Include a course when its subject course-listing page references it or its last edit is on or after July 1, 2026. BTEC uses the btech listing and UXD uses muxd. Exclude deactivation proposals, Hiatus courses and BIOL 2035. When a page reference is missing, require a valid last-edit date. The extractor derives renumberings from included records and rejects ambiguous old identities. Normalize those identities in the graph, Argos sections, and curated selectors.

Use proposed fields at a chair or dean workflow step. For previously approved records with unsubmitted changes and no open workflow, use the displayed previous field values. BTEC 2050's explicitly reviewed current prerequisite is retained when the source matches the reviewed wording.

The projection recognizes selected in-college courses and the external placeholders in `../external-courses.json`, which belong to `Non-CSET Departments`. Convert ISA 2050 to ANA 2050 and omit obsolete WEB references. Omit references to excluded courses. Map ENER 2310 to ENER 3310 in the reviewed ENER 4310 text and MECH 3415 to MTRN 3415 in the reviewed MTRN 3410 text. Preserve the ECE 2210 and MTRN 3410 lab corequisites and the four senior-project scheduling amendments.

General syntax parsing takes precedence. Reviewed source corrections apply only on an exact field match when general parsing fails. Scope interpretations and exceptions in the projection also require an exact match. Review unmatched wording instead of silently applying a previous correction. Ignore placement-score and higher-level alternatives for the scheduling graph. Preserve the source text in the XML capture.

The planner normalizes course workload, contact-hour ranges, short title, description, schedule type, classification code, delivery, required-course response and detailed rotation. Classification is its CourseLeaf code, schedule type uses lowercase underscore-separated text, and delivery uses the values in `spec/input.md`. Missing values remain absent. Argos supplies historical section details, including listing workload and credits.
