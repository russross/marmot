Term lint proposal
==================

Compute advisory findings in the client from one verified snapshot of authored and prepared records. Expose scoped results through the client session. Evaluate the whole term before applying inspection scope. Cedar continues to govern edits.

Each finding has a stable rule code, integer presentation priority, display message, primary subject, and related typed natural keys. Use the rule code and subject, plus a discriminator when necessary, for row identity. Keep rule metadata beside its evaluator. Add a shared index only when rules need it.

Initial rules cover seasonal offerings, empty effective domains, ineffective section preference selectors, fully penalized domains, inconsistent weekly slot durations, contact minutes, and faculty workload. Reuse preparation diagnostics for empty domains. Keep local numbering conventions and configurable option-count thresholds in the audit script pending policy decisions.

Divide effective workload equally among distinct instructors of the primary listing, including unscheduled teaching and excluding SI. Use weekly contact hours times 50 unless a bell rule supplies minutes. Double full-term minutes in half-term blocks. SI defaults to one contact hour. See [time slots](../spec/time-slots.md) for the shared rules and [the API](../spec/api.md) for findings.

Use the server’s effective preference priority to identify inactive requests. See [preparation](../spec/processed.md#preferences-and-rpc-results) for applicability. Suppress duplicate reports for unmatched selectors and deferred balancing. A solver-only simplification caused by a particular scope does not make an authored preference inactive.


Seed workload comparison
------------------------

Compared the seed plan's primary, non-SI sections against their active Argos rows. All rows within each included section agreed on type, credits and WLF. Of 578 sections, 566 had positive credits. Among lectures 314/325 matched credits exactly. LBC had 77 each at 2× and 3×, two at 1.5× and one at 4×. LEL ranged from 1× to 3×. All 44 INV and 14 INT sections recorded zero. Ten of the twelve zero-credit sections recorded positive workload. These ratios describe one term and the imported college scope.

All three organic chemistry lecture sections (CHEM 2310 and 2320) record four student credits and five workload credits, with five 50-minute meetings per week. SE 4990-01 records 0.5 and three respectively, with one 150-minute meeting. The seven zero-workload lecture sections are BIOL 5900R-02 and -50, DES 4990-01, GEO 4099R-01, IT 4990-40, and MECH 4990-01 and -40A. All enrolled fewer than ten, but 69 of 77 lectures below ten enrollment still recorded the ordinary 1× workload.


INV covers individualized instruction and INT covers internships. Faculty can receive fractional workload for these activities even though all imported examples record zero. LEL matches combined lecture and lab. Its 19 primary sections span four workload ratios.

Future work includes enrollment-sensitive workload, fractional individualized and internship workload, mixed lecture/lab formulas, exceptions to fixed lab minutes and the interpretation of long or split lab meetings. Keep seed WLF and unresolved values visible during each review cycle.
