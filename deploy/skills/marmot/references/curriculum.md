Program constraints
===================

A program can select offerings beyond its own department. Keep the program, catalog department, section department and instructor affiliation independent. Program editors should show cross-department references and obtain actual edit decisions through review.

`inputs("conflict_group")` returns the authored groups. Preserve `ref.department`, `ref.program` and `ref.key` together. Fields include `description`, `priority`, `reduction`, `courses`, `sections` and `includes`. Each array replaces the complete set. Use listing codes for section selectors. Includes refer to other groups in the same program. Expansion visits each group once and applies the outer rule.

A priority-zero boost prohibits overlap. Soft boosts use levels 1–9. Within a program the strongest boost wins, a reduction weakens a soft rule and a reduction alone creates no conflict. A reduction of ten can remove soft pressure. Hard rules remain hard. Preparation excludes prerequisite-related pairs subject to direct corequisite rules, adjusts soft pressure for alternative offerings, drops priorities reaching ten, resolves aliases and combines surviving rules across programs. An unscheduled option can count as an alternative. `section_count_override` changes this calculation.

For participating physical meetings, hard rules prohibit each overlap. A soft offering pair contributes one violation if any participating pair overlaps. Read `inspect({kind:"sectionconflicts"})` for prepared summaries and `score()` for actual violations. Do not estimate the score by counting red cells. Reserve priority zero on boosts and anti-conflicts for an acting college administrator. A nonadministrator cannot change a hard rule, including by editing a set that contributes membership through includes. A reduction's unused priority is independent of this restriction. Always review before Save.


Student groups
--------------

List `inputs("student_group")` alongside conflict groups under each program. Both kinds use the same three key parts. Keep the kind in the UI identity because names can coincide. A group stores a description, optional expected `headcount`, an `enabled` switch and ordered requirements. Require priority 1–9 from every user, including administrators. For example, stage this in an open draft using the selected program and a user-supplied priority.

    await session.editInput({
        action: "add",
        ref: {kind:"student_group", department, program, key:name},
        fields: {priority, description, headcount, enabled:true, requirements:[
            {courses:["CS 4307","IT 2300"]},
            {courses:["CS 2810"]}
        ]}
    });

The first row means either database class. The next row is a separate requirement. Save the complete array of nonempty rows. Keep alternatives as a set within each row. Disabling preserves the input and removes all of its scoring effects.

The temporary implementation combines every course in the enabled group into one standalone conflict group. A reduction of 10 for each alternative set cancels soft pressure within that set across the same program, including pressure from authored groups. Hard rules and other programs can still force separation. The headcount does not scale penalties. Do not create extra conflict records in the UI or offer includes on student groups. Full path selection is deferred.

Same-time rules
---------------

An `anti_conflict` uses one source selector, a priority and target courses or section selectors. Select a numbered source on a split section. Bare target listings expand to participating meetings. When the source and at least one compatible target are placed, a matching target must use the exact same slot to satisfy the rule. It need not share a room. Priority zero requires the match. Opposite term halves do not match. A soft rule counts one violation for the unmet source.

For two courses with unequal counts ask which source must match which targets. Cross-listing means sharing a physical activity. Same-day scheduling needs a precise definition of acceptable day combinations. Neither can be inferred from a course-level “same time” toggle.
