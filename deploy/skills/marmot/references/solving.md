Choosing and reviewing a solve
==============================

The solver places the physical meetings built from concrete registrations. It does not choose teachers, create sections, satisfy a desired enrollment target or repair missing input records. Show the worker directory and the relevant scheduling scope before the user starts a run.

    for await (const workers of session.watchSolvers(signal)) {
        renderDirectory(workers);
    }

The directory is a stream. Keep it independent of the run controls. Pick an advertised worker and engine. Use the returned effective limits. Each worker runs one job. Availability can change between rendering and starting. An empty directory is a valid state.

| Engine   | Purpose |
|----------|---------|
| `search` | Explore alternatives with randomized moves. Can start from scratch or improve a placement. |
| `dfs`    | Improve an existing placement by exploring displacement sequences. Use `improve:true` and depth 1–8. |
| `sat`    | Solve priority levels in order with proof information. When full placement fails, look for maximum coverage. |

Make the start action explicit. `source:"live"` uses published data. `source:"draft"` includes an open draft. For a draft with authorized intermediate placements, `reviewPlacement` supports `{forSolve:true}` to defer score checks. The final candidate still needs ordinary review. Set `sections` to an explicit list of numbered physical meeting keys to narrow a run. Empty or omitted selects the caller's authorized scope, which can be much wider than the filtered screen. A personal run applies personal restrictions. Other activities can be fixed, including fixed absences.

    const id = await session.startSolve({
      worker: selectedWorker, source: "live", sections: confirmedMeetingKeys,
      settings: { engine: "search", seconds, memoryBytes, improve: true }
    });
    for await (const status of session.watchSolve(id, signal)) {
      showProgress(status);
      if (status.terminal) showResult(status);
    }

Report elapsed time, memory, score, stage and available proof information from the status. `cancelSolve(id)` requests a stop. Aborting an observer only stops observation. A timeout, cancellation or limit may still yield a candidate. A run works against captured data. If the initiating context still matches, an eligible result may already be staged. Check `staged` before applying anything. Otherwise compare the candidate with current data and review its edits as a batch. Never discard a user's newer draft to load a result.

Partial results
---------------

Inspect terminal `coverage` even when the run says complete. Show placed out of total physical meetings. Identify `fixed_absences` separately, then show each movable omission and its alternative trials. Group by equivalent displaced meetings and required matches. Expand the affected rooms, slots, instructors and fixed blockers. A diagnostic trial makes no changes.

If `optimal` is true, describe the number placed as maximal for the run's inputs and restrictions. The identity of the omitted meetings can vary. Coverage does not establish optimal curriculum or preference scores. Otherwise show the achieved count and say more may fit. Carry this notice through draft review. See the [coverage fields](../../api.md#partial-sat-candidates).
