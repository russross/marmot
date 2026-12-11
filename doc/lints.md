Term lint proposal
==================

Compute advisory findings in the client from one verified snapshot of authored and prepared records. Expose scoped results through the client session. Evaluate the whole term before applying inspection scope. Cedar continues to govern edits.

Each finding has a stable rule code, integer presentation priority, display message, primary subject, and related typed natural keys. Use the rule code and subject, plus a discriminator when necessary, for row identity. Keep rule metadata beside its evaluator. Add a shared index only when rules need it.

Initial rules cover seasonal offerings, empty effective domains, ineffective section preference selectors, fully penalized domains, inconsistent weekly slot durations, contact minutes, and faculty workload. Reuse preparation diagnostics for empty domains. Keep local numbering conventions and configurable option-count thresholds in the audit script pending policy decisions.

Compute workload from distinct assigned primary offerings including unscheduled teaching. Divide each known section workload total by the number of distinct instructors. Compare each supplied bound independently. Compute expected weekly contact minutes from effective credits times 50 times the format meeting multiplier, doubled for either half-term block. Check expected contact time when the format provides a formula. Flag an absent format on a section with eligible times. Use explicit section credits when present, otherwise inherit equal, known catalog credit bounds. Report unresolved credits for a variable-credit offering. The seed importer reads section workload_credits from WLF separately from Credits. Argos WLF is the recorded section workload. Name the nullable section field workload_credits and seed it from WLF, preserving both explicit zero and missing values. Lint missing section workloads so they can be filled during data input and preparation. Course formats describe formulas and may subdivide an Argos type. Refine those formulas with evidence from later cycles. Exclude supplemental instruction (SI) from faculty workload. For SI contact time use one credit, including the ordinary half-term adjustment, regardless of stored section credits.


Seed workload comparison
------------------------

Compared the seed plan's primary, non-SI sections against their active Argos rows. All rows within each included section agreed on type, credits and WLF. Of 578 sections, 566 had positive credits. Among lectures 314/325 matched credits exactly. LBC had 77 each at 2× and 3×, two at 1.5× and one at 4×. LEL ranged from 1× to 3×. All 44 INV and 14 INT sections recorded zero. Ten of the twelve zero-credit sections recorded positive workload. No catalog course in this seed plan has a populated format. These ratios describe one term and the imported college scope.

All three organic chemistry lecture sections (CHEM 2310 and 2320) record four student credits and five workload credits, with five 50-minute meetings per week. SE 4990-01 records 0.5 and three respectively, with one 150-minute meeting. The seven zero-workload lecture sections are BIOL 5900R-02 and -50, DES 4990-01, GEO 4099R-01, IT 4990-40, and MECH 4990-01 and -40A. All enrolled fewer than ten, but 69 of 77 lectures below ten enrollment still recorded the ordinary 1× workload.


Course format selection
-----------------------

Default lectures to ordinary lecture (1×). Allow manual selection of a case-by-case lecture format regardless of course number. Select it for ParksPass. Select a 1.25× workload and 1.25× meeting-time lecture format for CHEM 2310 and 2320 at import and make it available for manual selection.

In the seed, all 157 primary LBC sections have a course-consistent workload ratio. The 2× and 3× groups each contain 77 sections. BIOL 3230R has two 2-credit sections with 3 workload credits and GEO 1115 has one 1-credit section with 4 workload credits. All three meet 170 minutes weekly. Course identity is a better import selector than subject or raw meeting duration. Typical one-credit 2× and 3× labs occupy 110 and 170 minutes respectively. Keep workload and scheduled duration independent when selecting formats.

Proposed lab formats describe nominal meeting length, student credits and workload credits separately. Use a short length-only label for the ordinary one-credit format and qualify variants with their credit and workload values. Distinguish one meeting's duration from total weekly minutes. Treat the observed 110- and 170-minute slots as ordinary two- and three-hour lab slots. Resolve allowed duration variants before implementing the lint. Explicit section workload and credit values remain authoritative.

INV covers individualized instruction and INT covers internships. Faculty can receive fractional workload for these activities even though all imported examples record zero. LEL plausibly means combined lecture and lab. Its 19 primary sections span four workload ratios, so use course-level format selection until the institutional definition and formulas are known.

Future work includes enrollment-sensitive workload, fractional individualized and internship workload, mixed lecture/lab formulas, exceptions to fixed lab minutes and the interpretation of long or split lab meetings. Keep seed WLF and unresolved values visible during each review cycle.
