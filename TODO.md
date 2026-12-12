Marmot roadmap
==============

This file tracks open project-wide work. Keep term-specific findings and decisions in the [Fall 2027 review](data/fall2027-review.md). Update both when priorities change or work closes.


First live scheduling round
---------------------------

*   **Connect the UI.** Verify that users can inspect synchronized data, review lints, edit a draft and save a placement through the [client API](spec/api.md). Test permissions, stale edits and solver candidate review against the [development deployment](deploy/README.md).
*   **Resolve seed placement gaps.** Reconcile overlapping assignments and instructor rosters. Separate intentional shared meetings from scheduling conflicts before accepting the [starting placement](data/fall2027-review.md#placement-omissions).
*   **Track placement exceptions.** Let administrators mark exceptional placements such as Eric Pedersen’s overlapping sections. Retain the section, room, time and reason for human review. Flag exceptions in lints, exclude them from solver runs and include them in the finished placement exported to the university system. Keep this separate from ordinary solver and scoring rules.
*   **Review catalog decisions.** Confirm unresolved Argos codes, review section overrides and fill missing values. Keep routine choices distinguishable from conflicts in the [section review](data/fall2027-review.md#courseleaf-and-argos-review).
*   **Validate meeting rules.** Review [time slot exceptions and room hints](spec/time-slots.md#evidence-under-review), confirm half-term minutes and agree on room eligibility. Expose numbering and session exceptions to administrators. See [eligibility and numbering](data/fall2027-review.md#eligibility-and-numbering).
*   **Reconcile curriculum and preferences.** Review carried-forward references to absent sections and confirm instructor identities before relying on conflict and workload reports. See [faculty and curriculum](data/fall2027-review.md#faculty-and-curriculum).


Accepted designs awaiting implementation
----------------------------------------

No specification currently marks a section as **target**. When a design is accepted ahead of implementation, link its marked specification here.


Open design decisions
---------------------

*   **Consider a common placement overlay.** Could administrators handle both Eric Pedersen’s overlapping sections and one-off borrowed room and time allocations with the same mechanism? Run ordinary checks and solvers first, then overlay the marked placements for human review and university export. Preserve the reason and flag each exception in lints. Decide how to show collisions with the solved schedule and what to do when a solver finds a regular placement for the same section. Test whether this also handles other unusual cases while keeping exception logic out of individual constraints.
*   **Borrowed rooms.** Preserve [late allocations](data/fall2027-review.md#borrowed-rooms) without treating them as general availability. Explore these and other options before choosing a design.
    *   The leading option is a placement override outside normal eligibility. Depending on run scope, give the solver only the locked pair (keep it or displace the section entirely), or only the regular choices (move the section and keep its historical placement as a reference). Avoid steering future schedules toward borrowed space.
    *   Alternatively, allow multiple sets of room and time combinations per section. SCI 4750-01 could use COE 118 only at MWF 11:00 or a selection of SET rooms at a wider range of times. Compare the cost of changing the current room × time model across preparation, scoring, editing and both solvers.
*   **Meetings with multiple patterns.** Decide how to represent shared components and meetings that change rooms during the week. Use the [five unresolved listings](data/fall2027-review.md#meeting-patterns-and-seed-conflicts) to evaluate options.
*   **Curriculum scoring.** Evaluate the [curriculum proposal](doc/curriculum-design.md) against the [current scoring contract](spec/scoring.md). The proposal remains provisional.
*   **Deployment coordination.** Revisit how to coordinate server, protocol and browser releases when the UI connects. See [development deployment](AGENTS.md#development-deployment).
