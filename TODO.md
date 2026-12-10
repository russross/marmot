Fall 2027 scheduling decisions
==============================

This is the handoff for the first live scheduling round. The seed is the final Fall 2026 university schedule carried forward as the Fall 2027 pre-draft. The importer filters to the college's prefixes and excludes administrative and off-site listings according to the current suffix rules. See [the import notes](data/README.md) for sources, commands, and override formats.

Regenerate the review from the current working tree:

    data/seed-server --dry-run > /tmp/fall2027-plan.json

The JSON contains `issues` grouped by finding, the proposed input records, and the seed assignments eligible to apply. Use `data/audit` against a bootstrapped test server to review the resulting prepared snapshot.


Meeting patterns and seed conflicts
-----------------------------------

Multi-pattern slots were deferred. Keep the current weekly slot and placement representation until there is agreement on how to model these cases:

| Listing                         | Argos meeting rows                                                | Decision needed |
|---------------------------------|-------------------------------------------------------------------|-----------------|
| `BTEC 2050-01`, `BTEC 2050-02` | Both Tue 11:00–12:50 in SET 303. Other rows are Tue 09:00–09:50 and Tue 10:00–10:50 respectively, in the same room. | Confirm whether the common component is a single shared activity. |
| `BTEC 4800-01`                  | Mon/Wed 16:00–18:50 and Fri 14:00–16:50 in SET 312                  | Verify both components and credit-to-minute expectations. |
| `CHEM 3100-01`                  | Mon/Tue/Wed 10:00–10:50 in SET 420 and Tue 16:00–18:50 in SNOW 103   | Decide whether to model linked activities, rooms per meeting pattern, or an exact exception. |
| `GEO 3550-01`                   | Mon/Wed 11:00–11:50 and Wed 12:00–14:45 in SET 527                   | Verify both components and review single-activity representation. |

The current report identifies 15 overlapping seed pairs. None is an A-versus-B pair. In particular, `CHEM 2315-01` overlaps `CHEM 4800R-07B` during B, so block support does not resolve it. Review the source dates, rooms, instructor rosters and possible shared meetings before overriding an overlap.

Four rooms are missing from the curated inventory: COE 118 (`SCI 4750-01`), GCB 320 and 322, and UHB 242 (six SI meetings). Confirm the room identities and capacities, then add them to the inventory or map them to existing room names.


Faculty and catalog
-------------------

-   Obtain a complete instructor source. This Argos export shows at most one distinct instructor per active CRN. The other campus report lists both instructors for `BIOL 5910-01` and `BIOL 6910-01`. Those two meetings stay separate. Confirm the instructor rosters before treating the placements and faculty conflicts as authoritative.
-   Resolve Patrick Schwab's affiliation tie between Engineering and Earth, Energy and Environmental Science. Resolve the conflicting Steven Sullivan identity shown on `MATH 1060-03`.
-   Review the Argos catalog fallback records for `MATH 900` and `MATH 980`.
-   Review the carried-forward curriculum and Computing preference references. One conflict group, four anti-conflict rules, and 15 preference requests reference sections absent from this term. Their original declarations remain in the curated input.


Eligibility and numbering
-------------------------

-   Verify contact minutes for A/B classes before applying a multiplier. Twice the weekly meeting time is a hypothesis. The conflict rules can use the blocks independently of credit-to-minute formulas.
-   Expand stable time patterns from the report by type, delivery, weekly minutes, course, and room. The current run has 43 entries without a bell rule, 105 without a covering tag, and 26 weekly-minute mismatches. Review lab, studio, and off-bell patterns first. Keep exact room eligibility until a room classification is agreed.
-   Confirm whether numbering `50–59` permits starts at 17:00 or 17:15. Twelve seed listings start then. Keep the evening bell-tag boundary at 18:00 unless the bell policy itself changes.
-   Expose the section-number checks for administrators. The seed report checks the online evidence for `40–49` and the meeting starts for `50–59`. The administration workflow should present mismatches for review and correction, including Argos session disagreement with an A/B suffix.
