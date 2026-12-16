import type { PlacementEdit, PlacementReview, Session, SolveRequest } from "./engine";
import { groups, integer, requireEnd } from "./repl-edits";

export const schedulingHelp = {
    projections: "projections · Show timetable, workload and lint reports including staged changes.",
    timetable: "timetable · Show published registrations and physical meetings in the selected scope.",
    destinations: "destinations MEETING · Show trial moves, displacements and score changes before review.",
    score: "score · Explain the full term score including staged changes.",
    move: "move MEETING SLOT|- [ROOM] · Stage a move including required displacements. Use - to unplace.",
    place: "place [--for-solve] MEETING SLOT|- [ROOM] [-- MEETING SLOT|- [ROOM] ...] · Stage exact assignments together.",
    initialize: "initialize · Stage an empty first placement. Moves and placements initialize automatically.",
    refresh: "refresh placements · Accept updated assignment before-values, then run review.",
    workers: "workers · List available workers, limits and active runs.",
    solve: `solve WORKER live|draft sat|search|dfs SECONDS MEMORY_MIB [options] [-- MEETING ...]
  Options: improve personal depth=N stop=N min=PRIORITY:COUNT (repeat min for different priorities).
  DFS requires improve and depth=1 through depth=8. Search accepts an optional depth.
  Omit meeting keys for the authorized scope. Use follow ID to collect a result.`,
    follow: "follow ID · Stream progress and stage an eligible candidate. Ctrl-C stops watching only.",
    cancel: "cancel ID · Request cancellation. Follow the run to collect any final candidate.",
};

function assignment(args: string[]): PlacementEdit {
    const [section, slot, room] = args;
    if (!section || !slot || room === "" || args.length > 3 || (slot === "-" && room)) {
        throw new Error("Expected MEETING SLOT [ROOM] or MEETING -.");
    }
    return { section, slot: slot === "-" ? null : slot, room: room ?? null };
}

export function solveRequest(args: string[]): SolveRequest {
    const [worker, source, engine, duration, memory, ...rest] = args;
    if (!worker || (source !== "live" && source !== "draft") || (engine !== "sat" && engine !== "dfs" && engine !== "search")
        || !duration || !memory) throw new Error(schedulingHelp.solve);
    const seconds = integer(duration), memoryBytes = integer(memory) * 1024 * 1024;
    if (!seconds || !memoryBytes) throw new Error("Time and memory limits must be positive.");
    const split = rest.indexOf("--");
    const sections = split < 0 ? undefined : rest.slice(split + 1);
    if (sections && (!sections.length || sections.some(key => !key.trim()))) throw new Error("Supply meeting keys after --.");
    const options = split < 0 ? rest : rest.slice(0, split);
    let improve = false, personal = false, dfsDepth: number | undefined, stopAfterPriority: number | undefined;
    const minimumHallpasses: Record<number, number> = {};
    for (const option of options) {
        if (option === "improve" && !improve) improve = true;
        else if (option === "personal" && !personal) personal = true;
        else if (engine !== "sat" && option.startsWith("depth=") && dfsDepth === undefined) dfsDepth = integer(option.slice(6));
        else if (engine === "sat" && option.startsWith("stop=") && stopAfterPriority === undefined) stopAfterPriority = integer(option.slice(5));
        else if (engine === "sat" && /^min=\d+:\d+$/.test(option)) {
            const [priority, count] = option.slice(4).split(":").map(integer);
            if (priority in minimumHallpasses) throw new Error("Duplicate minimum for priority " + priority);
            minimumHallpasses[priority] = count;
        } else throw new Error("Unexpected solver option " + option + ". See help solve.");
    }
    if (engine === "dfs" && (!improve || !dfsDepth)) throw new Error("DFS requires improve and depth=1 through depth=8.");
    return { worker, source, personal, sections, settings: {
        engine, seconds, memoryBytes, improve, dfsDepth, stopAfterPriority, minimumHallpasses,
    } };
}

export async function schedule(session: Session, command: string, args: string[], signal: AbortSignal): Promise<boolean> {

    let proposal: PlacementReview;
    const initial = session.summary().placement === "absent" && !session.preview()?.initializesPlacement;
    switch (command) {
        case "projections":
            requireEnd(args);
            console.log(JSON.stringify(session.draftReports(), null, 2));
            return true;
        case "timetable":
            requireEnd(args);
            console.log(JSON.stringify(session.timetable(), null, 2));
            return true;
        case "destinations":
            if (args.length !== 1) throw new Error(schedulingHelp.destinations);
            console.log(JSON.stringify(session.destinations(args[0]), null, 2));
            return true;
        case "score":
            requireEnd(args);
            console.log(JSON.stringify(session.score(), null, 2));
            return true;
        case "move":
            proposal = session.reviewMove(assignment(args));
            break;
        case "place": {
            const forSolve = args[0] === "--for-solve";
            const edits = groups(forSolve ? args.slice(1) : args).map(assignment);
            proposal = session.reviewPlacement(edits, initial, { forSolve });
            break;
        }
        case "initialize":
            requireEnd(args);
            if (!initial) throw new Error("A placement already exists.");
            proposal = session.reviewPlacement([], true);
            break;
        case "refresh":
            if (args.length !== 1 || args[0] !== "placements") throw new Error(schedulingHelp.refresh);
            console.log(JSON.stringify(await session.refreshPlacement(), null, 2));
            console.log("Run review before committing.");
            return true;
        case "workers":
            requireEnd(args);
            for await (const workers of session.watchSolvers(signal)) {
                console.log(JSON.stringify(workers, null, 2));
                break;
            }
            return true;
        case "solve":
            console.log("Run", await session.startSolve(solveRequest(args)));
            return true;
        case "follow":
            if (args.length !== 1) throw new Error(schedulingHelp.follow);
            for await (const status of session.watchSolve(args[0], signal)) {
                console.log(status.terminal ? JSON.stringify(status, null, 2)
                    : `${status.phase} · ${status.elapsed_ms} ms · ${status.memory_bytes} bytes · ${status.best_score.join(",")} ${status.detail}`);
                if (status.staged) console.log("Candidate staged. Use review, commit or rollback.");
            }
            return true;
        case "cancel":
            if (args.length !== 1) throw new Error(schedulingHelp.cancel);
            await session.cancelSolve(args[0]);
            console.log("Cancellation requested.");
            return true;
        default: throw new Error("Unknown scheduling command.");
    }
    const { decision, edits } = proposal;
    const report = JSON.stringify({ edits, decision }, null, 2);
    if (decision.status !== "accepted") throw new Error(report);
    console.log(report);
    session.stagePlacement(proposal);
    console.log("Staged. Use review, commit or rollback.");
    return true;
}
