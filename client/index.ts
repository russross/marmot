import init, { Cache, bind_policy_review, decode_policy_review, decode_root, decode_identity, decode_session, decode_solve_preview, encode_commit, encode_login, encode_set_password } from "./generated/marmot_browser.js";
import { Dataset, type Delta } from "./records";
import { InspectionIndex, type Inspection, type Query, type Scope } from "./inspection";
import { Draft, type DraftEntry, type DraftPreview, type PlacementDraftEntry, type PlacementEdit, type WriteResult } from "./draft";
import { identity, refOf, sameInput, type InputRef, type InputValue, type InputWrite } from "./inputs";
import { encodePolicyChanges, type PolicyChange, type PolicyReview, type PolicyState } from "./policy";
import { RpcError, Transport } from "./transport";

export type { PolicyChange, PolicyReview, PolicyScope, PolicyState } from "./policy";
export { inputKinds, inputLabel } from "./inputs";
export type { InputKind, InputPatch, InputRef, InputValue, InputWrite } from "./inputs";
export type { DraftEntry, DraftPreview, PlacementDraftEntry, PlacementEdit, WriteResult } from "./draft";
export { kinds, scopeLabel } from "./inspection";
export type { Detail, Inspection, Item, Kind, Query, Scope } from "./inspection";

export interface Summary {
    readonly term: string | null;
    readonly root: string;
    readonly departments: number;
    readonly programs: number;
    readonly courses: number;
    readonly sections: number;
    readonly faculty: number;
    readonly rooms: number;
    readonly timeslots: number;
    readonly diagnostics: number;
    readonly placement: "absent" | "active";
    readonly unplaced: number | null;
}

export type ConnectionState =
    | { readonly phase: "ready" }
    | { readonly phase: "reconnecting"; readonly message: string }
    | { readonly phase: "closed" };

export interface ObservedChange {
    readonly action: "added" | "changed" | "removed";
    readonly record: string;
    readonly location: string;
}
export type SessionEvent =
    | { readonly type: "update"; readonly summary: Summary; readonly changes: readonly ObservedChange[] }
    | { readonly type: "connection"; readonly state: ConnectionState }
    | { readonly type: "scope"; readonly scope: Scope }
    | { readonly type: "draft"; readonly preview: DraftPreview | null }
    | { readonly type: "stale"; readonly entries: readonly DraftEntry[] };

type Unsubscribe = () => void;
let wasm: ReturnType<typeof init> | undefined;

export interface Credentials {
    readonly account: string;
    readonly password: string;
    readonly actingRole?: "college-admin";
}

/** Open a synchronized term session with a local input draft. */
export async function connect(endpoint: string, options: { signal?: AbortSignal; credentials?: Credentials } = {}): Promise<Session> {
    wasm ??= init().catch((error: unknown) => {
        wasm = undefined;
        throw error;
    });
    await wasm;
    return ClientSession.open(endpoint, options.signal, options.credentials);
}

export type CommitPreview =
    | { readonly status: "accepted"; readonly score_delta: readonly number[] | null; readonly eligibility_digest?: readonly number[] }
    | { readonly status: "denied"; readonly action?: string; readonly resource?: string }
    | { readonly status: "personal-score"; readonly message: string }
    | { readonly status: "protected-score"; readonly priority: number; readonly before: number; readonly after: number }
    | { readonly status: "conflict"; readonly keys: readonly string[] }
    | { readonly status: "invalid"; readonly message: string };

export interface PlacementReview {
    readonly root: string;
    readonly edits: readonly PlacementEdit[];
    readonly decision: CommitPreview;
}

export interface SolverPreview {
    readonly root: string;
    readonly movable: readonly string[];
    readonly edits: readonly PlacementEdit[];
    readonly score_delta: readonly number[];
    readonly solve_metadata?: readonly number[] | null;
}

export interface Session {
    readonly scope: Scope;
    readonly connection: ConnectionState;
    summary(): Summary;
    scopes(): readonly Scope[];
    selectScope(scope: Scope): void;
    inspect(query: Query): readonly Inspection[];
    watchInspection(query: Query, listener: (rows: readonly Inspection[]) => void): Unsubscribe;
    subscribe(listener: (event: SessionEvent) => void): Unsubscribe;
    allowsAction(action: string, resourceKey: string): boolean;
    readInput(ref: InputRef): InputValue | undefined;
    editInput(write: InputWrite): Promise<WriteResult>;
    begin(): void;
    preview(): DraftPreview | null;
    reviewDraft(): CommitPreview | null;
    reviewMove(edit: PlacementEdit): PlacementReview;
    reviewPlacement(edits: readonly PlacementEdit[], initialize?: boolean): PlacementReview;
    stagePlacement(review: PlacementReview): void;
    refreshPlacement(): Promise<readonly PlacementDraftEntry[]>;
    solvePreview(sections?: readonly string[], mode?: "speculative" | "placement"): Promise<SolverPreview>;
    reviewSolverPreview(candidate: SolverPreview | Uint8Array): PlacementReview;
    reviewPolicy(changes: readonly PolicyChange[]): Promise<PolicyReview>;
    applyPolicy(review: PolicyReview): Promise<string>;
    setPassword(account: string, password: string | null): Promise<void>;
    refresh(ref?: InputRef): Promise<readonly DraftEntry[]>;
    commit(): Promise<WriteResult>;
    rollback(ref?: InputRef): void;
    close(): void;
}

class ClientSession implements Session {
    private readonly data = new Dataset();
    private index: InspectionIndex;
    private readonly listeners = new Set<(event: SessionEvent) => void>();
    private readonly views = new Set<() => void>();
    private selected: Scope = { level: "college" };
    private state: ConnectionState = { phase: "ready" };
    private actor: string | undefined;
    private publishedRoot: string;
    private draft: Draft | null = null;
    private readonly placementReviews = new WeakMap<PlacementReview, {
        draft: Draft;
        original: Draft | null;
        root: string;
        originalChanges: string | undefined;
        scoreReview: Draft["scoreReview"];
    }>();
    private readonly policyReviews = new WeakMap<PolicyReview, Uint8Array>();
    private pendingPolicy: { review: PolicyReview; sending: boolean } | undefined;
    private lastDraft: DraftPreview | null = null;
    private syncQueue: Promise<void> = Promise.resolve();

    private constructor(
        private readonly abort: AbortController,
        private readonly transport: Transport,
        private readonly cache: Cache,
        private readonly identity?: Pick<Credentials, "actingRole"> & { token: Uint8Array },
    ) {
        this.publishedRoot = cache.root();
        this.data.apply(JSON.parse(cache.entries()) as Delta[]);
        this.index = new InspectionIndex(this.data);
    }

    static async open(endpoint: string, signal?: AbortSignal, credentials?: Credentials): Promise<Session> {
        const abort = new AbortController();
        const transport = new Transport(endpoint, abort.signal);
        const cancel = () => abort.abort();
        signal?.throwIfAborted();
        signal?.addEventListener("abort", cancel, { once: true });
        let cache: Cache | undefined;
        let token: Uint8Array | undefined;
        try {
            if (credentials) {
                token = decode_session(await transport.call("Login", encode_login(credentials.account, credentials.password)));
                transport.authorize(token, credentials.actingRole);
            }
            cache = new Cache(await transport.call("BulkLoad"));
            abort.signal.throwIfAborted();
            const session = new ClientSession(abort, transport, cache, credentials && token && {
                actingRole: credentials.actingRole, token,
            });
            await session.refreshIdentity();
            abort.signal.addEventListener("abort", () => {
                signal?.removeEventListener("abort", cancel);
                session.setConnection({ phase: "closed" });
                session.listeners.clear();
                session.views.clear();
                cache?.free();
            }, { once: true });
            void session.follow();
            return session;
        } catch (error) {
            signal?.removeEventListener("abort", cancel);
            cache?.free();
            throw error instanceof Error ? error : new Error(String(error));
        }
    }

    allowsAction(action: string, resourceKey: string): boolean {
        return this.actor !== undefined && !this.abort.signal.aborted &&
            this.cache.allows_action(this.actor, this.identity?.actingRole === "college-admin", action, resourceKey);
    }

    get scope(): Scope { return { ...this.selected }; }
    get connection(): ConnectionState { return { ...this.state }; }

    summary(): Summary {
        const term = this.data.values("term")[0]?.name ?? null;
        const score = this.data.values("placement_score", true)[0];
        return {
            term, root: this.publishedRoot, departments: this.data.values("department").length,
            programs: this.data.values("program").length, courses: this.data.values("course").length,
            sections: this.data.values("section").length, faculty: this.data.values("faculty").length,
            rooms: this.data.values("room").length, timeslots: this.data.values("slot").length,
            diagnostics: this.data.values("diagnostic").length,
            placement: this.data.values("placement").length ? "active" : "absent",
            unplaced: score?.unplaced.length ?? null,
        };
    }

    scopes(): Scope[] { return this.index.scopes(); }

    selectScope(scope: Scope): void {
        this.abort.signal.throwIfAborted();
        const matches = this.scopes().find((item) => equalsScope(item, scope));
        if (!matches) throw new Error("This scope is unavailable in the current term.");
        if (equalsScope(matches, this.selected)) return;
        if (this.draft) throw new Error("Finish the current draft before switching scope.");
        this.selected = matches;
        this.emit({ type: "scope", scope: this.scope });
        this.publishViews();
    }

    inspect(query: Query): Inspection[] { return this.index.inspect(this.selected, query); }

    watchInspection(query: Query, listener: (rows: readonly Inspection[]) => void): Unsubscribe {
        this.abort.signal.throwIfAborted();
        const captured = { kind: query.kind, terms: [...query.terms ?? []] };
        let previous: string | undefined;
        const publish = () => {
            const rows = this.inspect(captured);
            const fingerprint = JSON.stringify(rows);
            if (fingerprint === previous) return;
            previous = fingerprint;
            listener(rows);
        };
        this.views.add(publish);
        this.notify(publish);
        return () => { this.views.delete(publish); };
    }

    subscribe(listener: (event: SessionEvent) => void): Unsubscribe {
        this.abort.signal.throwIfAborted();
        if (!this.listeners.size) this.lastDraft = this.preview();
        this.listeners.add(listener);
        return () => { this.listeners.delete(listener); };
    }

    private lookup = (ref: InputRef): InputValue | undefined => {
        const target = identity(ref);
        const kind = ref.kind;
        const value = this.data.values(kind).find((record) => identity(refOf(kind, record)) === target);
        return value && { kind, value } as InputValue;
    };

    private staged = (ref: InputRef): InputValue | undefined => (
        this.draft ? this.draft.value(ref, this.lookup) : this.lookup(ref)
    );

    readInput(ref: InputRef): InputValue | undefined {
        const value = this.staged(ref);
        return structuredClone(value);
    }

    begin(): void {
        this.abort.signal.throwIfAborted();
        if (this.draft) throw new Error("An edit draft is already open.");
        this.draft = new Draft("batch", this.term());
        this.publishDraft();
    }

    async editInput(write: InputWrite): Promise<WriteResult> {
        this.abort.signal.throwIfAborted();
        const existing = this.draft;
        const draft = existing ?? new Draft("single", this.term());
        draft.requireOpen();
        if (existing?.mode === "single" && !draft.has(write.ref)) {
            throw new Error("Resolve the pending single edit before editing another input.");
        }
        draft.stage(write, this.lookup);
        if (existing?.mode === "batch") {
            this.publishDraft();
            return { status: "staged" };
        }
        if (!existing && draft.empty) return { status: "unchanged" };
        this.draft = draft;
        return this.commit();
    }

    preview(): DraftPreview | null {
        return this.draft?.view(this.lookup, this.assignment) ?? null;
    }

    private readonly assignment = (section: string) =>
        this.data.values("assignment").find((assignment) => assignment.section === section);

    reviewDraft(): CommitPreview | null {
        const draft = this.draft;
        if (!draft || draft.empty) return null;
        const decision = this.previewCommit(draft.request ?? encode_commit(draft.term, new Uint8Array([1]), draft.changes(), undefined, undefined, draft.solveMetadata));
        if (draft.state === "open" && draft.hasPlacement) {
            draft.scoreReview = decision.status === "accepted" && decision.score_delta
                ? { delta: decision.score_delta.slice(), eligibility: decision.eligibility_digest?.slice() } : undefined;
        }
        return decision;
    }

    reviewMove(edit: PlacementEdit): PlacementReview {
        this.abort.signal.throwIfAborted();
        this.draft?.requireOpen();
        const draft = this.draft && !this.draft.empty
            ? encode_commit(this.draft.term, new Uint8Array([1]), this.draft.changes()) : undefined;
        let edits: readonly PlacementEdit[];
        try {
            edits = JSON.parse(this.cache.propose_move(edit.section, edit.slot ?? undefined, edit.room ?? undefined, draft)) as readonly PlacementEdit[];
        } catch (error) {
            return { root: this.publishedRoot, edits: [structuredClone(edit)], decision: { status: "invalid", message: String(error) } };
        }
        return this.reviewPlacement(edits, this.summary().placement === "absent");
    }

    reviewPlacement(edits: readonly PlacementEdit[], initialize = false): PlacementReview {
        return this.reviewPlacementDraft(edits, initialize);
    }

    private reviewPlacementDraft(edits: readonly PlacementEdit[], initialize: boolean, metadata?: Uint8Array): PlacementReview {
        this.abort.signal.throwIfAborted();
        const original = this.draft;
        const draft = (original ?? new Draft("batch", this.term())).withPlacement(edits, this.assignment, initialize);
        draft.solveMetadata = metadata;
        const decision = this.previewCommit(encode_commit(draft.term, new Uint8Array([1]), draft.changes(), undefined, undefined, draft.solveMetadata));
        const review: PlacementReview = { root: this.publishedRoot, edits: structuredClone(edits), decision };
        if (decision.status === "accepted") {
            this.placementReviews.set(review, {
                draft, original, root: this.publishedRoot, originalChanges: original?.changes(), scoreReview: decision.score_delta ? { delta: decision.score_delta.slice(), eligibility: decision.eligibility_digest?.slice() } : undefined,
            });
        }
        return review;
    }

    stagePlacement(review: PlacementReview): void {
        this.abort.signal.throwIfAborted();
        const proposal = this.placementReviews.get(review);
        if (!proposal || proposal.root !== this.publishedRoot ||
            proposal.original !== this.draft || proposal.originalChanges !== this.draft?.changes()) {
            throw new Error("Review placement changes against the current draft and snapshot before staging.");
        }
        this.draft?.requireOpen();
        proposal.draft.scoreReview = proposal.scoreReview;
        this.placementReviews.delete(review);
        this.draft = proposal.draft;
        this.publishDraft();
    }

    async solvePreview(sections: readonly string[] = [], mode: "speculative" | "placement" = "speculative"): Promise<SolverPreview> {
        this.abort.signal.throwIfAborted();
        if (!this.identity) throw new Error("Sign in before requesting a solver preview.");
        const request = this.cache.encode_solve_preview([...sections], mode === "placement");
        return JSON.parse(decode_solve_preview(await this.transport.call("PreviewSolve", request))) as SolverPreview;
    }

    reviewSolverPreview(candidate: SolverPreview | Uint8Array): PlacementReview {
        this.abort.signal.throwIfAborted();
        const preview = candidate instanceof Uint8Array ? JSON.parse(decode_solve_preview(candidate)) as SolverPreview : candidate;
        if (preview.root !== this.publishedRoot) throw new Error("The solver candidate uses a stale snapshot.");
        return this.reviewPlacementDraft(preview.edits, this.summary().placement === "absent",
            preview.solve_metadata ? Uint8Array.from(preview.solve_metadata) : undefined);
    }

    async reviewPolicy(changes: readonly PolicyChange[]): Promise<PolicyReview> {
        this.abort.signal.throwIfAborted();
        if (!this.identity || !changes.length) throw new Error("An authenticated session and policy changes are required.");
        const root = this.publishedRoot;
        const reviewedChanges = structuredClone(changes);
        const request = this.cache.encode_policy(
            this.term(), crypto.getRandomValues(new Uint8Array(16)), encodePolicyChanges(reviewedChanges),
        );
        const bytes = await this.transport.call("Preview", request);
        const review: PolicyReview = { root, changes: reviewedChanges, result: JSON.parse(decode_policy_review(bytes)) as PolicyState };
        this.policyReviews.set(review, bind_policy_review(request, bytes));
        return review;
    }

    async applyPolicy(review: PolicyReview): Promise<string> {
        this.abort.signal.throwIfAborted();
        const body = this.policyReviews.get(review);
        if (!body) throw new Error("Review policy changes before applying them.");
        if (this.pendingPolicy?.sending || (this.pendingPolicy && this.pendingPolicy.review !== review)) {
            throw new Error("Resolve the pending policy transaction first.");
        }
        const retrying = this.pendingPolicy !== undefined;
        this.pendingPolicy = { review, sending: true };
        let root: string;
        try {
            root = decode_root(await this.transport.call("Apply", body));
        } catch (error) {
            if (error instanceof RpcError &&
                ([3, 10].includes(error.code) || (!retrying && [7, 16].includes(error.code)))) {
                this.pendingPolicy = undefined;
            }
            else this.pendingPolicy = { review, sending: false };
            throw error;
        }
        this.pendingPolicy = undefined;
        this.policyReviews.delete(review);
        await this.synchronize().catch(() => {});
        return root;
    }

    async setPassword(account: string, password: string | null): Promise<void> {
        this.abort.signal.throwIfAborted();
        if (!this.identity) throw new Error("Sign in before changing a password.");
        await this.transport.call("SetPassword", encode_set_password(
            this.identity.token, this.identity.actingRole === "college-admin", account, password ?? undefined,
        ));
    }

    private previewCommit(request: Uint8Array): CommitPreview {
        this.abort.signal.throwIfAborted();
        if (!this.actor) return { status: "denied" };
        return JSON.parse(this.cache.preview_transaction(
            this.actor, this.identity?.actingRole === "college-admin", request,
        )) as CommitPreview;
    }

    async refresh(ref?: InputRef): Promise<readonly DraftEntry[]> {
        const draft = this.activeDraft();
        draft.requireOpen();
        draft.state = "refreshing";
        this.publishDraft();
        try {
            await this.synchronize();
            this.abort.signal.throwIfAborted();
            // No mutation could enter the draft during the network read.
            // Apply the approved values together without writing them.
            draft.state = "open";
            return draft.refresh(this.lookup, this.assignment, ref);
        } finally {
            draft.state = "open";
            this.publishDraft();
        }
    }

    async refreshPlacement(): Promise<readonly PlacementDraftEntry[]> {
        const draft = this.activeDraft();
        draft.requireOpen();
        draft.state = "refreshing";
        this.publishDraft();
        try {
            await this.synchronize();
            this.abort.signal.throwIfAborted();
            draft.state = "open";
            return draft.refreshPlacement(this.assignment, this.summary().placement === "active");
        } finally {
            draft.state = "open";
            this.publishDraft();
        }
    }

    rollback(ref?: InputRef): void {
        const draft = this.activeDraft();
        draft.discard(ref);
        if (!ref || (draft.mode === "single" && draft.empty)) this.draft = null;
        this.publishDraft();
    }

    async commit(): Promise<WriteResult> {
        const draft = this.activeDraft();
        if (draft.state !== "outcome-unknown") draft.requireOpen();
        if (draft.empty) {
            this.draft = null;
            this.publishDraft();
            return { status: "unchanged" };
        }
        if (!draft.request && draft.hasPlacement && !draft.scoreReview) {
            throw new Error("Review the current placement draft before committing.");
        }
        let request: Uint8Array;
        try {
            request = draft.request ?? encode_commit(draft.term, crypto.getRandomValues(new Uint8Array(16)), draft.changes(),
                draft.scoreReview && Int32Array.from(draft.scoreReview.delta),
                draft.scoreReview?.eligibility && Uint8Array.from(draft.scoreReview.eligibility), draft.solveMetadata);
        } catch (error) {
            this.publishDraft();
            throw new Error(String(error));
        }
        const retrying = draft.state === "outcome-unknown";
        draft.request = request;
        draft.state = "submitting";
        this.publishDraft();
        let root: string;
        try {
            root = decode_root(await this.transport.call("Commit", request));
        } catch (error) {
            // An unavailable connection can leave the server's outcome
            // unknown. Freeze and retry the same idempotent request.
            const rejected = error instanceof RpcError &&
                (error.code === 3 || error.code === 10 || (!retrying && (error.code === 7 || error.code === 16)));
            draft.state = rejected ? "open" : "outcome-unknown";
            if (rejected) {
                draft.request = undefined;
                draft.scoreReview = undefined;
            }
            this.publishDraft();
            if (!rejected) throw new Error(`Commit outcome unknown. Retry commit. ${String(error)}`);
            throw error;
        }
        this.draft = null;
        this.publishDraft();
        // The receipt confirms the write. Read through the same anti-entropy
        // path as a remote change, even if the stream hint has yet to arrive.
        await this.synchronize().catch(() => {});
        return { status: "saved", root };
    }

    close(): void { this.abort.abort(); }

    private term(): string {
        const term = this.data.values("term")[0]?.name;
        if (!term) throw new Error("Seed a term before editing inputs.");
        return term;
    }

    private activeDraft(): Draft {
        this.abort.signal.throwIfAborted();
        if (!this.draft) throw new Error("No edit draft is open.");
        return this.draft;
    }

    private publishDraft(): void {
        if (!this.listeners.size) return;
        const preview = this.preview();
        const prior = this.lastDraft;
        if (JSON.stringify(prior) === JSON.stringify(preview)) return;
        this.lastDraft = preview;
        // Own commits can arrive through WatchRoot before the receipt. Wait
        // for the write outcome before classifying them as stale changes.
        const stale = preview?.state === "submitting" ? [] : preview?.entries.filter((entry) => {
            if (!entry.stale) return false;
            const previous = prior?.entries.find((old) => identity(old.ref) === identity(entry.ref));
            return !previous?.stale || prior?.state === "submitting" || !sameInput(previous.current, entry.current)
                || previous.destinationOccupied !== entry.destinationOccupied;
        }) ?? [];
        this.emit({ type: "draft", preview: structuredClone(preview) });
        if (stale.length) this.emit({ type: "stale", entries: stale });
    }

    private synchronize(): Promise<void> {
        const next = this.syncQueue.then(() => this.reconcile());
        this.syncQueue = next.catch(() => {});
        return next;
    }

    private async follow(): Promise<void> {
        const signal = this.abort.signal;
        let failures = 0;
        while (!signal.aborted) {
            try {
                // Watch notifications are hints. Always read the current
                // root, including when a watch reconnects after an outage.
                for await (const _ of this.transport.watch()) {
                    await this.synchronize();
                    signal.throwIfAborted();
                    this.setConnection({ phase: "ready" });
                    failures = 0;
                }
                throw new Error("Scheduling update stream ended.");
            } catch (error) {
                if (signal.aborted) break;
                const message = error instanceof Error ? error.message : String(error);
                this.setConnection({ phase: "reconnecting", message });
                if (!signal.aborted) await pause(Math.min(250 * 2 ** failures++, 5_000), signal);
            }
        }
    }

    private async refreshIdentity(): Promise<void> {
        if (!this.identity) return;
        this.actor = undefined;
        try {
            const bytes = await this.transport.call("WhoAmI");
            this.actor = decode_identity(bytes, this.cache.root()) ?? undefined;
        } catch (error) {
            if (!(error instanceof RpcError) || error.code !== 16) throw error;
        }
    }

    private async reconcile(): Promise<void> {
        const from = this.cache.root();
        const root = await this.transport.call("GetRoot");
        this.abort.signal.throwIfAborted();
        if (!this.cache.start(root)) {
            if (!this.actor) await this.refreshIdentity();
            return;
        }

        let json: string;
        let nodeRounds = 0;
        let bulkFallback = false;
        try {
            while (true) {
                const request = this.cache.request();
                if (!request.length) break;
                nodeRounds++;
                const nodes = await this.transport.call("GetNodes", request);
                this.abort.signal.throwIfAborted();
                this.cache.receive(nodes);
            }
            json = this.cache.finish();
        } catch (error) {
            if (!(error instanceof RpcError) || error.code !== 9) throw error;
            bulkFallback = true;
            const snapshot = await this.transport.call("BulkLoad");
            this.abort.signal.throwIfAborted();
            json = this.cache.reload(snapshot);
        }

        const deltas = JSON.parse(json) as Delta[];
        const paths = deltas.map(({ path, after }) => [path, after === null]);
        const report = this.cache.reconciliation_report(from, nodeRounds, bulkFallback, JSON.stringify(paths));
        void this.transport.call("ReportReconciliation", report).catch(() => {});
        if (!deltas.length) return;
        await this.refreshIdentity().catch(() => {});
        this.abort.signal.throwIfAborted();
        this.data.apply(deltas);
        this.index = new InspectionIndex(this.data);
        this.publishedRoot = this.cache.root();
        this.emit({ type: "update", summary: this.summary(), changes: deltas.map(({ path, before, after }) => ({
            action: before ? (after ? "changed" : "removed") : "added",
            record: Object.keys(after ?? before ?? {})[0],
            location: path.join(" / "),
        })) });
        this.publishViews();
        this.publishDraft();
    }

    private setConnection(state: ConnectionState): void {
        if (JSON.stringify(state) === JSON.stringify(this.state)) return;
        this.state = state;
        this.emit({ type: "connection", state: this.connection });
    }

    private emit(event: SessionEvent): void {
        for (const listener of [...this.listeners]) this.notify(() => listener(event));
    }

    private publishViews(): void {
        for (const publish of [...this.views]) this.notify(publish);
    }

    private notify(callback: () => void): void {
        try { callback(); } catch (error) { console.error("Marmot client subscriber failed:", error); }
    }
}

function equalsScope(a: Scope, b: Scope): boolean {
    switch (a.level) {
        case "college": return b.level === "college";
        case "department": return b.level === "department" && a.department === b.department;
        case "program": return b.level === "program" && a.department === b.department && a.program === b.program;
        case "faculty": return b.level === "faculty" && a.faculty === b.faculty;
    }
}

function pause(ms: number, signal: AbortSignal): Promise<void> {
    return new Promise((resolve) => {
        const done = () => {
            clearTimeout(timer);
            signal.removeEventListener("abort", done);
            resolve();
        };
        const timer = setTimeout(done, ms);
        signal.addEventListener("abort", done, { once: true });
    });
}
