Timetable interaction and scores
================================

Separate published geometry from a potential edit. Draw `watchTimetable` results using `placement.slot` and the nullable `placement.room`. If the view has `placement:"absent"`, the first placement has not been initialized. In an active timetable, a null meeting placement is unplaced. A non-null `stored` assignment can survive as historical evidence after an eligibility change invalidates it. Show it in the inspector alongside the lint. Never draw it as an occupied block.

On selection
------------

Request `session.destinations(physicalKey)` once per selection or after a draft or synchronized change. Use the returned rows to highlight grid targets. Each trial starts from the same projected schedule including staged changes. No trial mutates the draft. A roomless activity has a null room. An empty list means no current time and room combination. Inspect the domain, tags, attendance and diagnostics. Finish renames before requesting destinations.

*   `displaced` names other meetings that would be unplaced. Include meetings outside the selected view when explaining consequences.
*   `broken_matches` names hard exact-time sources violated by the trial. Resolve these in an explicit batch if possible.
*   `score_delta` is the trial score minus the current draft score. It is provisional. No trial grants permission, bypasses protected scores or authorizes displacement. Discard old highlights on any relevant change.

On drop
-------

    const review = session.reviewMove(target);
    showDecision(review.decision, review.edits);
    // Proceed only after the user accepts this exact review.
    if (review.decision.status === "accepted") {
        session.stagePlacement(review);
        renderPreview(session.draftReports());
    }

Use the original review object once. A changed root or draft invalidates it. A null slot requests unplacement. For a swap or coordinated edit pass every destination and removal to `reviewPlacement(edits, initialize)`. Use physical keys in `section`. Set initialize for the first placement. A batch does not infer displacements. Rename drafts require explicit write keys. Review the entire draft again before Save. Staging a move changes no published assignment.

How to explain a score
----------------------

`session.score()` is a whole-term report with staged changes included, or null before placement initialization. The 50 levels are minimized in order. Compare the first differing level. A reduction at level 2 wins regardless of increases at levels 3–49. Never sum levels or turn them into a percentage. Level 0 counts unplaced meetings in an admissible schedule. Hard conflicts prevent an invalid placement from being accepted. Levels 1–9 express curriculum costs and 10–49 effective faculty preferences.

Each `violations` entry carries a priority, display message and meeting keys. Render the message as text. Link all keys. Some faculty rules involve the entire roster. Count each violation once even if displayed on several meetings. The term score stays global while a department filter is active. A preference can be violated several times if several independently counted meetings or intervals trigger it.

Full review compares placements against the baseline projected onto the edited inputs. That delta can differ from a single trial's delta. Lints are advisory input feedback, distinct from scoring or commit authority. If projection fails, show the validation result and keep editing available.
