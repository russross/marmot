import { workflows, actionGroups } from "./workflows";
export { workflows, timetable, grantGroup, actionGroups } from "./workflows";
export type { PolicyScope } from "./policy";
import { action_names } from "./generated/marmot_browser.js";
import {
    connect as open,
    type Session as Engine,
    type InputWrite,
    type InputRef,
    type CommitPreview,
    type SolveRequest,
} from "./engine";
import { fields } from "./catalog";
import { Graph, Query, links, type Batch, type Results, type Ref, type Kind, type Expression } from "./query";
import { collectLints, facultyWorkloads } from "./lints";
import { inputKinds } from "./inputs";
export {
    release,
    addSection,
    addMeeting,
    shareMeeting,
    supplementalInstruction,
    concurrentTeaching,
    containedMeeting,
} from "./engine";
export type {
    Credentials,
    InputKind,
    InputWrite,
    InputRef,
    PlacementEdit,
    PolicyChange,
    SolverSettings,
    SolveRequest,
} from "./engine";
export { from, at, type Expression, type Ref, type Kind, Query, Selection } from "./query";
export type { Records } from "./records";

export type Snapshot<R> = { root: string; revision: number | null; rows: R[] };
export type Update<R> = { status: "ready"; snapshot: Snapshot<R> } | { status: "unavailable"; reason: string };
class View {
    #graph?: Graph;
    #version = "";
    constructor(
        protected readonly engine: Engine,
        private readonly local: boolean,
    ) {
        engine.subscribe((event) => {
            if (event.type === "connection" && event.state.phase === "closed") {
                this.#graph?.close();
                this.#graph = undefined;
            }
        });
    }
    private graph() {
        if (this.engine.connection.phase === "closed") throw Error("Session closed");
        const version = this.engine.root + (this.local ? ":" + this.engine.revision : "");
        if (!this.#graph || version !== this.#version) {
            const next = new Graph(this.engine.dataset(this.local), this.engine.score(this.local)?.violations ?? []);
            this.#graph?.close();
            this.#graph = next;
            this.#version = version;
        }
        return this.#graph;
    }
    batch<B extends Batch>(queries: B): Snapshot<Results<B>> {
        const rows = Object.fromEntries(
            Object.entries(queries).map(([name, q]) => [name, this.graph().run(q instanceof Query ? q.expression : q)]),
        ) as Results<B>;
        return { root: this.engine.root, revision: this.local ? this.engine.revision : null, rows: [rows] };
    }
    page<K extends Kind, R>(q: Query<K, R>, limit: number, cursor?: string): Snapshot<R> & { next: string | null };
    page(q: Expression, limit: number, cursor?: string): Snapshot<unknown> & { next: string | null };
    page(q: Query<Kind, unknown> | Expression, limit: number, cursor?: string) {
        if (!Number.isSafeInteger(limit) || limit < 1 || limit > 1000) throw Error("Page size must be 1–1000");
        const expr = q instanceof Query ? q.expression : q;
        const snap = this.query(expr);
        const version = JSON.stringify([expr, snap.root, snap.revision]);
        const [base, offset] = cursor === undefined ? [version, 0] : JSON.parse(cursor);
        if (base !== version || !Number.isSafeInteger(offset) || offset < 0) throw Error("Stale or invalid cursor");
        return {
            ...snap,
            rows: snap.rows.slice(offset, offset + limit),
            next: offset + limit < snap.rows.length ? JSON.stringify([version, offset + limit]) : null,
        };
    }
    query<K extends Kind, R>(q: Query<K, R>): Snapshot<R>;
    query(q: Expression): Snapshot<unknown>;
    query(q: Expression | Query<Kind, unknown>) {
        const rows = this.graph().run(q instanceof Query ? q.expression : q);
        return { root: this.engine.root, revision: this.local ? this.engine.revision : null, rows };
    }
    watch<K extends Kind, R>(q: Query<K, R>, receive: (event: Update<R>) => void): () => void;
    watch(q: Expression, receive: (event: Update<unknown>) => void): () => void;
    watch(q: Expression | Query<Kind, unknown>, receive: (event: Update<unknown>) => void) {
        const expr = structuredClone(q instanceof Query ? q.expression : q);
        return this.observe(() => this.query(expr), receive);
    }
    watchBatch<B extends Batch>(queries: B, receive: (event: Update<Results<B>>) => void) {
        const copy = JSON.parse(JSON.stringify(queries)) as B;
        return this.observe(() => this.batch(copy), receive);
    }
    private observe<R>(read: () => Snapshot<R>, receive: (event: Update<R>) => void) {
        let last: string | undefined;
        const send = () => {
            let event: Update<R>;
            try {
                event = { status: "ready", snapshot: read() };
            } catch (e) {
                event = { status: "unavailable", reason: String(e) };
            }
            const key = JSON.stringify(event.status === "ready" ? event.snapshot.rows : event);
            if (key !== last) {
                last = key;
                receive(event);
            }
        };
        const stop = this.engine.subscribe((e) => {
            if (e.type === "update" || (this.local && e.type === "draft")) send();
        });
        try {
            send();
        } catch (e) {
            stop();
            throw e;
        }
        return stop;
    }
    explain(from: Ref, via: string, to: Ref) {
        return this.graph().explain(from, via, to);
    }
    lints() {
        return collectLints(this.engine.dataset(this.local));
    }
    workloads() {
        return structuredClone([...facultyWorkloads(this.engine.dataset(this.local)).values()]);
    }
}
type Review = { decision: CommitPreview | null; changes: ReturnType<Engine["preview"]> };
type Change =
    | InputWrite
    | { action: "link" | "unlink"; ref: InputRef<"section">; via: "instructors"; to: InputRef<"faculty"> };
class DraftView extends View {
    #accepted?: Review;
    #revision = -1;
    #retry?: Review;
    get state() {
        return this.engine.preview();
    }
    async stage(changes: readonly Change[]) {
        if (!changes.length) throw Error("Empty batch");
        const rosters = new Map<string, string[]>();
        const writes = changes.map((c): InputWrite => {
            if ("via" in c) {
                if (
                    c.via !== "instructors" ||
                    c.ref.kind !== "section" ||
                    c.to.kind !== "faculty" ||
                    !["link", "unlink"].includes(c.action)
                )
                    throw Error("Invalid roster change");
                const current = this.engine.readInput(c.ref);
                if (current?.kind !== "section") throw Error("Missing section");
                const names = new Set(rosters.get(c.ref.key) ?? current.value.faculty);
                if (c.action === "link") names.add(c.to.key);
                else names.delete(c.to.key);
                const faculty = [...names].sort();
                rosters.set(c.ref.key, faculty);
                return { action: "edit", ref: c.ref, fields: { faculty } };
            }
            if (c.action === "edit" && "faculty" in c.fields && Array.isArray(c.fields.faculty))
                rosters.set(c.ref.key, c.fields.faculty);
            return c;
        });
        if (!this.state) this.engine.begin();
        await this.engine.editInputs(writes);
        return this.state;
    }
    review(): Review {
        const review = { decision: this.engine.reviewDraft(), changes: this.state };
        this.#accepted = review.decision?.status === "accepted" ? review : undefined;
        this.#revision = this.engine.revision;
        return review;
    }
    async commit(review: Review) {
        if (this.state?.state === "outcome-unknown") {
            if (review !== this.#retry) throw Error("Retry the original review");
        } else if (!this.#accepted || review !== this.#accepted || this.#revision !== this.engine.revision)
            throw Error("Review required");
        this.#retry = review;
        return this.engine.commit();
    }
    refresh(ref?: InputRef) {
        return this.engine.refresh(ref);
    }
    discard(ref?: InputRef) {
        this.engine.rollback(ref);
    }
    score() {
        return this.engine.score();
    }
    destinations(meeting: string) {
        return this.engine.destinations(meeting);
    }
    reviewMove(...args: Parameters<Engine["reviewMove"]>) {
        return this.engine.reviewMove(...args);
    }
    reviewPlacement(...args: Parameters<Engine["reviewPlacement"]>) {
        return this.engine.reviewPlacement(...args);
    }
    stagePlacement(...args: Parameters<Engine["stagePlacement"]>) {
        return this.engine.stagePlacement(...args);
    }
    refreshPlacement() {
        return this.engine.refreshPlacement();
    }
}
export async function connect(...args: Parameters<typeof open>) {
    const e = await open(...args);
    const live = new View(e, false),
        draft = new DraftView(e, true);
    return {
        get account() {
            return e.account;
        },
        get actingRole() {
            return e.actingRole;
        },
        get connection() {
            return e.connection;
        },
        live,
        draft,
        describe: () =>
            structuredClone({
                fields,
                links,
                inputKinds,
                actions: action_names(),
                actionGroups,
                workflows: Object.fromEntries(
                    Object.entries(workflows).map(([name, select]) => [name, select("$name").selectAll().expression]),
                ),
                scopes: ["term", "department", "resource", "program"],
                reads: "universal",
            }),
        check: (requests: readonly { action: string; ref: Ref }[]) =>
            requests.map(({ action, ref }) => {
                const key = "program" in ref ? [ref.department, ref.program, ref.key].join("\0") : ref.key;
                return {
                    action,
                    ref,
                    allowed: e.allowsAction(action, ref.kind === "term" ? "term" : ref.kind + "/" + key),
                };
            }),
        policy: { review: e.reviewPolicy.bind(e), commit: e.applyPolicy.bind(e) },
        solver: {
            workers: e.watchSolvers.bind(e),
            start: (r: SolveRequest & { selection?: Expression | Query<"meeting", unknown> }) => {
                if (r.source !== "live" && r.source !== "draft") throw Error("Choose live or draft");
                if (r.selection !== undefined) {
                    if (r.sections !== undefined) throw Error("Choose one solver selection");
                    const q = r.selection instanceof Query ? r.selection.expression : r.selection;
                    const rows = (r.source === "draft" ? draft : live).query(q).rows;
                    const sections = rows.map((row) => {
                        if (
                            !row ||
                            typeof row !== "object" ||
                            !("ref" in row) ||
                            !row.ref ||
                            typeof row.ref !== "object" ||
                            !("kind" in row.ref) ||
                            row.ref.kind !== "meeting" ||
                            !("key" in row.ref) ||
                            typeof row.ref.key !== "string"
                        )
                            throw Error("Expected physical meetings");
                        return row.ref.key;
                    });
                    r = { ...r, sections };
                }
                if (r.sections?.length === 0) throw Error("Empty solver selection");
                return e.startSolve(r);
            },
            watch: (id: string, signal?: AbortSignal) => e.watchSolve(id, signal, false),
            cancel: e.cancelSolve.bind(e),
        },
        subscribe: e.subscribe.bind(e),
        setPassword: e.setPassword.bind(e),
        logout: e.logout.bind(e),
        close: e.close.bind(e),
    };
}
export type Session = Awaited<ReturnType<typeof connect>>;
