import { joinMeetings, dissolveMeetingJoin } from "./section";
import { workflows, actionGroups } from "./workflows";
export { workflows, timetable, grantGroup, actionGroups } from "./workflows";
export type { PolicyScope, RoleConfiguration } from "./policy";
import { action_names, canonical_digest } from "./generated/marmot_browser.js";
import {
    connect as open,
    type Session as Engine,
    type InputWrite,
    type Principal,
    type PlacementEdit,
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
    joinMeetings,
    dissolveMeetingJoin,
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

export type { Principal };
export type ReadRequest =
    | { op: "query"; query: Expression }
    | { op: "explain"; from: Ref; via: string; to: Ref }
    | { op: "score" }
    | { op: "destinations"; meeting: string }
    | { op: "check"; principal: Principal; action: string; ref: Ref };
export type Receipt = { request: ReadRequest; checksum: string; view: "live" | "draft" };
export type Validation =
    | { status: "matched" }
    | { status: "changed"; current: unknown; receipt: Receipt }
    | { status: "unavailable"; reason: string };
export type Snapshot<R> = { root: string; revision: number | null; rows: R[]; receipts: Record<string, Receipt> };
type Single<R> = Snapshot<R> & { receipt: Receipt };
function resource(ref: Ref) {
    const key = "program" in ref ? [ref.department, ref.program, ref.key].join("\0") : ref.key;
    return ref.kind === "term" ? "term" : ref.kind + "/" + key;
}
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
    meetingSelector(ref: { meetingId: string } | { joinId: string }): string | undefined {
        return this.engine.meetingSelector(ref, this.local);
    }

    private receipt(request: ReadRequest, result: unknown): Receipt {
        const term = this.engine.dataset(false).values("term")[0]?.name ?? null;
        const checksum = canonical_digest("marmot-read-v1", JSON.stringify([term, request, result]));
        return { request: structuredClone(request), checksum, view: this.local ? "draft" : "live" };
    }
    private evaluate(r: ReadRequest): unknown {
        switch (r.op) {
            case "query":
                return this.graph().run(r.query);
            case "explain":
                return this.explain(r.from, r.via, r.to);
            case "score":
                return this.engine.score(this.local);
            case "destinations":
                return this.engine.destinations(r.meeting, this.local);
            case "check":
                if (!r.principal.account) throw Error("Specify an account");
                return this.engine.allowsAction(
                    r.action,
                    resource(r.ref),
                    r.principal.account,
                    r.principal.actingRole === "college-admin",
                );
            default:
                throw Error("Unknown read request");
        }
    }
    read(request: ReadRequest) {
        const result = this.evaluate(request);
        return { result, receipt: this.receipt(request, result) };
    }
    validate(receipts: readonly Receipt[]): Validation[] {
        return receipts.map((prior): Validation => {
            try {
                if (prior.view !== (this.local ? "draft" : "live")) throw Error("Wrong receipt view");
                const { result, receipt } = this.read(prior.request);
                return receipt.checksum === prior.checksum
                    ? { status: "matched" }
                    : { status: "changed", current: result, receipt };
            } catch (e) {
                return { status: "unavailable", reason: String(e) };
            }
        });
    }
    batch<B extends Batch>(queries: B): Snapshot<Results<B>> {
        const entries = Object.entries(queries).map(
            ([name, q]) => [name, this.query(q instanceof Query ? q.expression : q)] as const,
        );
        const rows = Object.fromEntries(entries.map(([name, s]) => [name, s.rows])) as Results<B>;
        const receipts = Object.fromEntries(entries.map(([name, s]) => [name, s.receipt]));
        return { root: this.engine.root, revision: this.local ? this.engine.revision : null, rows: [rows], receipts };
    }
    page<K extends Kind, R>(q: Query<K, R>, limit: number, cursor?: string): Single<R> & { next: string | null };
    page(q: Expression, limit: number, cursor?: string): Single<unknown> & { next: string | null };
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
    query<K extends Kind, R>(q: Query<K, R>): Single<R>;
    query(q: Expression): Single<unknown>;
    query(q: Expression | Query<Kind, unknown>) {
        const query = q instanceof Query ? q.expression : q;
        const rows = this.graph().run(query);
        const receipt = this.receipt({ op: "query", query }, rows);
        return {
            root: this.engine.root,
            revision: this.local ? this.engine.revision : null,
            rows,
            receipt,
            receipts: { result: receipt },
        };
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
            const key = JSON.stringify(
                event.status === "ready"
                    ? Object.entries(event.snapshot.receipts).map(([name, r]) => [name, r.checksum])
                    : event,
            );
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
    | { action: "link" | "unlink"; ref: InputRef<"section">; via: "instructors"; scope?: "section" | "crossListing"; to: InputRef<"faculty"> };
function resolveWrites(engine: Engine, changes: readonly Change[], local: boolean) {
    const rosters = new Map<string, string[]>();
    const expanded = changes.flatMap((change): Change[] => {
        if (!("via" in change) || change.scope === "section") return [change];
        const data = engine.dataset(local);
        const cross = new Set(data.values("meeting").filter(m => m.cross_listed).map(m => m.code));
        const links = data.values("section_meeting").filter(link => cross.has(link.meeting));
        const listing = (code: string) => code.slice(0, code.lastIndexOf("."));
        const groups = new Set(links.filter(link => listing(link.code) === change.ref.key).map(link => link.meeting));
        const members = new Set([change.ref.key]);
        for (const link of links) if (groups.has(link.meeting)) members.add(listing(link.code));
        return [...members].map(key => ({ ...change, ref: { ...change.ref, key } }));
    });
    return expanded.map((c): InputWrite => {
        if ("via" in c) {
            if (
                c.via !== "instructors" ||
                c.ref.kind !== "section" ||
                c.to.kind !== "faculty" ||
                !["link", "unlink"].includes(c.action)
            )
                throw Error("Invalid roster change");
            const current = engine.readInput(c.ref, local);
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
}
class DraftView extends View {
    #accepted?: Review;
    #revision = -1;
    #retry?: Review;
    get state() {
        return this.engine.preview();
    }
    async stage(changes: readonly Change[]) {
        if (!changes.length) throw Error("Empty batch");
        const writes = resolveWrites(this.engine, changes, true);
        if (!this.state) this.engine.begin();
        await this.engine.editInputs(writes);
        return this.state;
    }
    joinMeetings(meetingIds: readonly string[], options: Parameters<typeof joinMeetings>[1]) {
        const codes = meetingIds.map(meetingId => {
            const code = this.meetingSelector({meetingId});
            if (code === undefined) throw Error(`Unknown meeting ID ${meetingId}`);
            return code;
        });
        return this.stage(joinMeetings(codes, options));
    }
    dissolveMeetingJoin(joinId: string) {
        const join = this.engine.dataset(true).values("prepared_join", true).find(row => row.id === joinId);
        if (!join) throw Error(`Unknown meeting join ID ${joinId}`);
        return this.stage(dissolveMeetingJoin([join.schedule, ...join.members.filter(code => code !== join.schedule)]));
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
export type Proposal = {
    version: 1;
    term: string;
    root: string;
    description: string;
    principal?: Principal;
    preconditions: readonly Receipt[];
    changes: ReturnType<Engine["resolved"]>;
    effects: CommitPreview;
    checksum: string;
};
export type SimulationRequest = {
    principal?: Principal;
    description?: string;
    preconditions?: readonly Receipt[];
    changes?: readonly Change[];
    placements?: readonly PlacementEdit[];
    initialize?: boolean;
    queries?: Batch;
};
function digest(value: unknown) {
    return canonical_digest("marmot-proposal-v1", JSON.stringify(value));
}
function transfers(e: Engine, live: View) {
    function simulate(request: SimulationRequest, existing?: Proposal["changes"]) {
        const {
            principal,
            description = "",
            preconditions = [],
            changes = [],
            placements = [],
            initialize = false,
            queries = {},
        } = request;
        const validations = live.validate(preconditions);
        if (validations.some((v) => v.status !== "matched")) return { validations };
        const simulation = e.simulate(existing ?? resolveWrites(e, changes, false), placements, initialize, principal);
        const { draft, decision } = simulation;
        const body: Omit<Proposal, "checksum"> = {
            version: 1,
            term: draft.term,
            root: e.root,
            description,
            principal: principal ?? (e.account ? { account: e.account, actingRole: e.actingRole } : undefined),
            preconditions: structuredClone(preconditions),
            changes: draft.resolved(),
            effects: decision,
        };
        const proposal = { ...body, checksum: digest(body) };
        const results: Record<string, unknown> = Object.create(null);
        if (Object.keys(queries).length) {
            try {
                const { data, violations } = simulation.projection();
                const graph = new Graph(data, violations);
                try {
                    for (const [name, q] of Object.entries(queries)) {
                        try {
                            results[name] = graph.run(q instanceof Query ? q.expression : q);
                        } catch (error) {
                            results[name] = { error: String(error) };
                        }
                    }
                } finally {
                    graph.close();
                }
            } catch (error) {
                return { validations, decision, proposal, projectionError: String(error) };
            }
        }
        return { validations, decision, proposal, results };
    }
    function receive(proposal: Proposal, adopt = false, override = false) {
        const { checksum, ...body } = structuredClone(proposal);
        if (body.version !== 1 || body.term !== e.summary().term || checksum !== digest(body))
            throw Error("Invalid proposal format, term or checksum");
        const validations = live.validate(body.preconditions);
        if (!override && validations.some((v) => v.status !== "matched")) return { validations, staged: false };
        const { draft, decision } = e.simulate(body.changes, [], false);
        if (digest(draft.resolved()) !== digest(body.changes))
            throw Error("Proposal did not reproduce the reviewed changes");
        const effectsChanged = digest(decision) !== digest(body.effects);
        const staged = adopt && decision.status === "accepted";
        if (staged) e.adopt(draft);
        return { validations, decision, effectsChanged, staged };
    }
    return {
        send: (account: string, proposal: Proposal) => e.sendProposal(account, JSON.stringify(proposal)),
        async *subscribe(signal: AbortSignal) {
            for await (const payload of e.listenProposals(signal)) {
                if (!payload) {
                    yield { type: "listening" } as const;
                    continue;
                }
                try {
                    const proposal: Proposal = JSON.parse(payload);
                    const { checksum, ...body } = proposal;
                    if (body.version !== 1 || digest(body) !== checksum) continue;
                    yield { type: "proposal", proposal } as const;
                } catch {
                    /* Ignore malformed untrusted envelopes. */
                }
            }
        },
        simulate: (request: SimulationRequest) => simulate(request),
        export: (preconditions: readonly Receipt[] = [], description = "") =>
            simulate({ preconditions, description }, e.resolved()),
        inspect: (proposal: Proposal) => receive(proposal),
        adopt: (proposal: Proposal, options?: { overridePreconditions?: boolean }) =>
            receive(proposal, true, options?.overridePreconditions === true),
    };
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
        proposals: transfers(e, live),
        dependents: { issue: e.issueDependent.bind(e), list: e.dependents.bind(e), revoke: e.revokeDependent.bind(e) },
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
                return {
                    action,
                    ref,
                    allowed: e.allowsAction(action, resource(ref)),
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
