import { rpc } from "./mcp";
import { createInterface } from "node:readline";
import { connect, type Credentials, type Expression, type Session, type Ref, type PolicyChange } from "./index";

type Draft = Session["draft"];
export type Request = { id: string } & (
    | { op: "describe" | "review" | "state" | "score" }
    | { op: "query" | "watch"; query: Expression; draft?: boolean }
    | { op: "explain"; from: Ref; via: string; to: Ref; draft?: boolean }
    | { op: "unwatch"; handle: string }
    | { op: "check"; requests: Parameters<Session["check"]>[0] }
    | { op: "stage"; changes: Parameters<Draft["stage"]>[0] }
    | { op: "policy"; changes: PolicyChange[] }
    | { op: "commit" | "discard"; handle: string }
    | { op: "refresh" | "workers" }
    | { op: "poll" | "adopt"; handle: string }
    | { op: "batch" | "watchBatch"; queries: Record<string, Expression>; draft?: boolean }
    | { op: "page"; query: Expression; limit: number; cursor?: string; draft?: boolean }
    | { op: "destinations"; meeting: string }
    | { op: "placement"; edits: Parameters<Draft["reviewPlacement"]>[0]; initialize?: boolean }
    | { op: "solve"; request: Parameters<Session["solver"]["start"]>[0] }
    | { op: "status" | "cancel"; run: string }
);

export async function agent(endpoint: string, credentials?: Credentials, mcp = false) {
    const session = await connect(endpoint, { credentials });
    const draft = session.draft;
    const watches = new Map<string, () => void>();
    const input = createInterface({ input: process.stdin, terminal: false });
    type Pending = { handle: string } & (
        | { kind: "draft"; review: ReturnType<Draft["review"]> }
        | { kind: "policy"; review: Awaited<ReturnType<Session["policy"]["review"]>> }
    );
    let pending: Pending | undefined;
    const latest = new Map<string, unknown>();
    let placement: { handle: string; result: ReturnType<Draft["reviewPlacement"]> } | undefined;
    const send = (data: unknown) => console.log(JSON.stringify(data));
    async function run(r: Request) {
        const view = "draft" in r && r.draft ? draft : session.live;
        switch (r.op) {
            case "batch":
                return view.batch(r.queries);
            case "page":
                return view.page(r.query, r.limit, r.cursor);
            case "poll": {
                if (!watches.has(r.handle)) throw Error("Unknown watch");
                const value = latest.get(r.handle);
                latest.delete(r.handle);
                return value ?? { unchanged: true };
            }
            case "destinations":
                return draft.destinations(r.meeting);
            case "placement":
                placement = { handle: crypto.randomUUID(), result: draft.reviewPlacement(r.edits, r.initialize) };
                return placement;
            case "adopt":
                if (!placement || placement.handle !== r.handle || pending?.kind === "policy")
                    throw Error("Expected placement handle");
                draft.stagePlacement(placement.result);
                pending = undefined;
                placement = undefined;
                return draft.state;
            case "workers":
                for await (const workers of session.solver.workers()) return workers;
                return [];
            case "solve":
                return session.solver.start(r.request);
            case "status":
                for await (const status of session.solver.watch(r.run)) return status;
                return null;
            case "cancel":
                await session.solver.cancel(r.run);
                return true;
            case "describe":
                return session.describe();
            case "query":
                return view.query(r.query);
            case "explain":
                return view.explain(r.from, r.via, r.to);
            case "watchBatch":
            case "watch": {
                if (watches.has(r.id)) throw Error("Duplicate watch");
                const publish = (event: unknown) => {
                    latest.set(r.id, event);
                    if (!mcp) send({ watch: r.id, event });
                };
                watches.set(r.id, "query" in r ? view.watch(r.query, publish) : view.watchBatch(r.queries, publish));
                return r.id;
            }
            case "unwatch":
                latest.delete(r.handle);
                watches.get(r.handle)?.();
                return watches.delete(r.handle);
            case "check":
                return session.check(r.requests);
            case "state":
                return draft.state;
            case "score":
                return draft.score();
            case "stage":
            case "refresh":
            case "review":
                if (pending?.kind === "policy" || draft.state?.state === "outcome-unknown")
                    throw Error("Resolve pending transaction");
                pending = undefined;
                if (r.op === "stage") return draft.stage(r.changes);
                if (r.op === "refresh") return draft.refresh();
                pending = { kind: "draft", handle: crypto.randomUUID(), review: draft.review() };
                return pending;
            case "policy":
                if (draft.state || pending) throw Error("Resolve pending transaction");
                pending = {
                    kind: "policy",
                    handle: crypto.randomUUID(),
                    review: await session.policy.review(r.changes),
                };
                return pending;
            case "commit":
            case "discard": {
                if (!pending || pending.handle !== r.handle) throw Error("Expected current review handle");
                let result: unknown = null;
                if (r.op === "commit")
                    result =
                        pending.kind === "draft"
                            ? await draft.commit(pending.review)
                            : await session.policy.commit(pending.review);
                else if (pending.kind === "draft") draft.discard();
                pending = undefined;
                return result;
            }
            default:
                throw Error("Unknown operation");
        }
    }
    try {
        for await (const line of input) {
            if (mcp) {
                const reply = await rpc(line, run);
                if (reply) send(reply);
                continue;
            }
            let id: string | null = null;
            try {
                const request: Request = JSON.parse(line);
                if (typeof request.id !== "string" || !request.id) throw Error("Missing request id");
                id = request.id;
                send({ id, result: await run(request) });
            } catch (error) {
                send({ id, error: String(error) });
            }
        }
    } finally {
        if (draft.state || pending?.kind === "policy") {
            send({ error: "Input ended with an unresolved transaction" });
            process.exitCode = 1;
        }
        session.close();
        input.close();
    }
}
