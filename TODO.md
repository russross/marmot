Marmot roadmap
==============

This file tracks open project-wide work. Keep term-specific findings and decisions in the [Fall 2027 review](data/fall2027-review.md). Update both when priorities change or work closes.


First live scheduling round
---------------------------

*   **Connect the UI.** Verify that users can inspect synchronized data, review lints, edit a draft and save a placement through the [client API](spec/api.md). Test permissions, stale edits and solver candidate review against the [development deployment](deploy/README.md).


Fall 2027 seed preparation complete
-----------------------------------

The [frozen seed](data/fall2027-review.md) is ready for department review. It preserves 453 historical assignments. The 14 remaining historical collisions, provisional meeting links, room capacities, roster questions, catalog decisions, bell rules and unmatched preferences belong to the chair review. Keep the historical reproduction check separate from scheduling with flexible tags.


Accepted designs awaiting implementation
----------------------------------------

No specification currently marks a section as **target**. When a design is accepted ahead of implementation, link its marked specification here.


Open design decisions
---------------------

*   **Borrowed rooms.** Preserve [late allocations](data/fall2027-review.md#borrowed-rooms) without treating them as general availability. Explore these and other options before choosing a design.
    *   The leading option is a placement override outside normal eligibility. Depending on run scope, give the solver only the locked pair (keep it or displace the section entirely), or only the regular choices (move the section and keep its historical placement as a reference). Avoid steering future schedules toward borrowed space.
    *   Alternatively, allow multiple sets of room and time combinations per section. SCI 4750-01 could use COE 118 only at MWF 11:00 or a selection of SET rooms at a wider range of times. Compare the cost of changing the current room × time model across preparation, scoring, editing and both solvers.
*   **Curriculum scoring.** Evaluate the [curriculum proposal](doc/curriculum-design.md) against the [current scoring contract](spec/scoring.md). The proposal remains provisional.
*   **Deployment coordination.** Revisit how to coordinate server, protocol and browser releases when the UI connects. See [development deployment](AGENTS.md#development-deployment).
