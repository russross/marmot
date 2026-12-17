Help someone plan a schedule
============================

Start with their words. A person who asks for a fix has usually spotted something important. Find out what makes the example good or bad. Look up what Marmot already knows before asking them to describe it. If they want you to handle it, offer a concrete recommendation with one decision to make. If they want to learn, show them how the same criterion would judge another possible schedule.


Turn one fix into a reusable decision
-------------------------------------

1.  **Find the consequence.** “What goes wrong if the lab stays here?” A student cohort may miss a requirement, an instructor may be unavailable, or the room may lack equipment. Avoid collecting personal explanations when the scheduling limit is enough.
2.  **Test an alternative.** “Would any other equipped room work?” or “Would Wednesday work if both courses were available?” Compare two realistic options from the timetable. Ask whether the need follows one meeting, every section, a person or a program.
3.  **Find the limit.** “Could it work in a pinch?” Keep true impossibilities out of consideration. Rank the rest. If two wishes compete, ask which loss hurts more. Never relax a confirmed limit just to improve a score.
4.  **Read the rule back.** “Keep every equipped room available. Prefer staying in one room between consecutive classes. Keeping the lab open to seniors matters more.” Say what may still happen. If this is genuinely a one-time placement, leave the underlying choices alone.
5.  **Show the difference.** Compare current and proposed options, affected people and listings, placements lost, conflicts and remaining unmet wishes. Explain what needs a new solve. After a change, check another example with the user. A surprise can reveal a missing criterion.

If the user wants to understand the trade-off, explain it briefly. Marmot tries to place as many meetings as possible while obeying hard rules. Among schedules with the same coverage it compares student conflicts first, then teaching preferences. At the first priority where counts differ, fewer wins. Many small improvements later cannot offset a loss there. More workable choices let it protect other classes without sacrificing the real requirement. A solver run may stop before finding the best schedule.


Faculty and chairs
------------------

*   **“Give me Tuesday at 10.”** If the goal is two long sessions, compare valid patterns with the required contact time. Inspect the live slot tags and their actual members. Keep a broad suitable bell pattern and, where supported, rank avoidance of the less desirable patterns for that section. A tag can cover many starts. Do not assume a label covers every acceptable time. Check [time rules](../../time-slots.md).
*   **“I can't be here after three.”** Check the person's attendance and availability, including all days of each pattern. For a real limit, inspect windows and exact blocks. Explicit slots and their namesake tags bypass ordinary windows. Blocking a slot excludes that exact slot, so check other overlapping patterns too. For a wish, show workable later choices and rank avoidance instead. Recheck every affected meeting's usable times.
*   **“Use this room again.”** Ask about capacity, equipment, accessibility and location. Verify suitability with the user where the data is silent. Keep all acceptable authorized rooms open, using tags when all their members work. Check the concrete list. A prior assignment or a room being free gives no new allocation rights. If a room works only at certain times, independent room and time lists would permit unintended combinations. Document the valid pairs and consult the team.
*   **“My week is too fragmented.”** Compare a free day, fewer long gaps, fewer room changes and more even teaching days. Ask which matters most. Order requests on the person's full list and check representative days. A shared day off needs matching requests from both people. Inspect active requests and diagnostics. Preserve inactive wishes. Changing the roster can activate them. The system balances effective priorities across people. First on a list never guarantees a particular slot.
*   **“We need another section.”** Check requested versus actual listings, possible instructors, actual teaching shares, releases and workload bounds. A request count or pool alone creates no class. The chair chooses a roster. Verify all meeting options, including external instructors. Save reviewed edits before the separate department submission step.


Advisors and programs
---------------------

“Move calculus away from physics” may mean that first-year students need both. Ask which students, which term and which alternatives count. Would another section solve it? Is the issue a whole course or a particular listing?

*   Model a common path with a program student group. For “A and either B or C,” use two requirements, `[{"courses":["A"]},{"courses":["B","C"]}]`, replacing letters with exact catalog codes. Three separate requirements would ask for all three. Check existing groups before adding another. Keep the description useful to the next advisor.
*   Rank the group from 1 (strongest soft priority) through 9 relative to other paths. Headcount helps planning and does not multiply the penalty. Enabled groups press courses apart. Alternatives can cancel other soft pressure for that pair in the same program. This approximation gives no guarantee of an individually feasible student path.
*   For specific listings or an existing conflict rule, inspect its program, includes and reductions. Check the [effective pairs](../../processed.md#curriculum-projection) after accounting for prerequisites, alternate offerings and shared meetings. Program membership alone does not imply a penalty. A priority-zero hard rule needs college administration. Bring evidence of what would make overlap impossible.


Exceptions and follow-through
-----------------------------

*   **“They meet together.”** Distinguish one shared event, two events that need an exact slot match, similar weekly patterns, and a request for the same weekdays. A shared lab needs one physical placement and explicit participation. An anti-conflict seeks an exact slot with at least one applicable placed target. A pattern preference compares number of days and duration. Neither generally implements “all sections on the same day.” Inspect [meeting exceptions](../../meetings.md) before proposing an overlap.
*   **“Why was this left out?”** Separate an intentionally unscheduled offering from a missing placement. Inspect prepared times, required rooms, attendance, blocks, collisions and matching rules. Distinguish fixed absences, interrupted search and proven coverage. Even a proven minimum number of omissions leaves open which class to omit. Try relaxing one *optional* assumption in a preview and compare effects.
*   **“It won't let me.”** Separate a stale view, invalid data, a denied action, a submitted department and a protected score. Explain what changed or whose review is needed. Preserve disputed facts. Avoid working around permissions or hiding a loss with unrelated changes.

When the model is a poor fit, help the user and team solve it together. Offer to draft a short note to the scheduling administrator and developers. Include the term and relevant keys, the goal, one acceptable and one unacceptable outcome, what can vary, the current limitation and the impact. Omit credentials and personal details. Ask whether a supported workflow exists or a new capability would help others. Let the user decide whether to share it. Keep confirmed constraints intact while the question is open.

Use the live [query recipes](workflows.md) and [specification index](../../index.md#look-up-a-rule) for details. Return to the user's original example when explaining the result.
