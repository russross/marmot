import version from "./release.json";
import type { FacultyWorkload, Lint } from "./lints";
export type { FacultyWorkload, Lint, LintRef } from "./lints";
import init, { Cache, encode_dependent, encode_revoke, decode_dependents, decode_dependent, encode_proposal, decode_delivery, decode_proposal, bind_policy_review, decode_policy_review, decode_root, decode_identity, decode_session, decode_solve_id, decode_solve_status, decode_worker_directory, encode_solve_id, encode_commit, encode_login, encode_set_password } from "./generated/marmot_browser.js";
import { Dataset, type Delta, type Records } from "./records";
import { InspectionIndex, type Inspection, type InputRow, type Timetable, type Query, type Scope } from "./inspection";
import { Draft, type DraftChanges, type DraftEntry, type DraftPreview, type PlacementDraftEntry, type PlacementEdit, type WriteResult } from "./draft";
import { identity, refOf, sameInput, type InputKind, type InputRef, type InputValue, type InputWrite } from "./inputs";
import { encodePolicyChanges, revocations, type PolicyChange, type PolicyReview, type PolicyState, type SubmissionEvent } from "./policy";
import { type LoginStorage, RpcError, Transport } from "./transport";

export type { PolicyChange, PolicyReview, PolicyScope, PolicyState, SubmissionEvent } from "./policy";
export { sectionDetails, addSection, addMeeting, shareMeeting, joinMeetings, dissolveMeetingJoin, supplementalInstruction, concurrentTeaching, containedMeeting } from "./section";
export { inputKinds, inputLabel } from "./inputs";
export type { InputKind, InputPatch, InputRef, InputValue, InputWrite } from "./inputs";
export type { DraftEntry, DraftPreview, PlacementDraftEntry, PlacementEdit, WriteResult } from "./draft";
export { kinds, scopeLabel } from "./inspection";
export type { Detail, InputRow, Timetable, TimetableMeeting, TimetableSection, Inspection, Item, Kind, Query, Scope } from "./inspection";

export const release = version.release;
export type Calendar = Records["term"];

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
    | { readonly phase: "upgrade-required"; readonly message: string }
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

export interface DependentInfo {
    id: string;
    expires_at: number;
    administrator: boolean;
    restricted: boolean;
    grants: string[];
}
export type Credentials = {dependent:string} | {
    readonly account: string;
    readonly password: string;
    readonly actingRole?: "college-admin";
}

/** Open a synchronized term session with a local input draft. */
export async function connect(endpoint: string, options: { signal?: AbortSignal; credentials?: Credentials; remember?: LoginStorage } = {}): Promise<Session> {
    wasm ??= init().catch((error: unknown) => {
        wasm = undefined;
        throw error;
    });
    await wasm;
    return ClientSession.open(endpoint, options.signal, options.credentials, options.remember);
}

export type CommitPreview =
    | { readonly status: "accepted"; readonly score_delta: readonly number[] | null; readonly eligibility_digest?: readonly number[] }
    | { readonly status: "denied"; readonly action?: string; readonly resource?: string }
    | { readonly status: "personal-score"; readonly message: string }
    | { readonly status: "protected-score"; readonly priority: number; readonly before: number; readonly after: number }
    | { readonly status: "conflict"; readonly keys: readonly string[] }
    | { readonly status: "invalid"; readonly message: string };

export interface Destination {
    readonly paired: readonly [section: string, slot: string] | null;
    readonly section: string;
    readonly slot: string;
    readonly room: string | null;
    readonly displaced: readonly string[];
    readonly broken_matches: readonly string[];
    readonly score_delta: readonly number[];
}

export interface DraftReports {
    readonly timetable: Timetable;
    readonly workloads: readonly FacultyWorkload[];
    readonly lints: readonly Lint[];
}

export interface ScoreReport {
    readonly levels: readonly number[];
    readonly violations: readonly {
        readonly priority: number;
        readonly message: string;
        readonly meetings: readonly string[];
    }[];
}

export interface PlacementReview {
    readonly root: string;
    readonly edits: readonly PlacementEdit[];
    readonly decision: CommitPreview;
}



export interface SolverSettings {
    readonly engine: "sat" | "search" | "dfs";
    readonly improve?: boolean;
    readonly dfsDepth?: number;
    readonly seconds: number;
    readonly memoryBytes: number;
    readonly stopAfterPriority?: number;
    readonly minimumHallpasses?: Readonly<Record<number, number>>;
}

export interface SolveRequest {
    readonly worker: string;
    readonly source: "live" | "draft";
    readonly sections?: readonly string[];
    readonly personal?: boolean;
    readonly settings: SolverSettings;
}

export interface SolverWorker {
    readonly name: string;
    readonly busy: boolean;
    readonly max_seconds: number;
    readonly max_memory_bytes: number;
    readonly engines: readonly SolverSettings["engine"][];
    readonly active_run: { readonly id: string } | null;
}

export interface CoverageReport {
    readonly total: number;
    readonly placed: number;
    readonly optimal: boolean;
    readonly fixed_absences: readonly { readonly section: string; readonly reason: string }[];
    readonly omissions: readonly {
        readonly section: string;
        readonly restricted_rooms: readonly string[];
        readonly trials: readonly PlacementTrial[];
    }[];
}

export interface PlacementTrial {
    readonly options: readonly { readonly slot: string; readonly room: string | null }[];
    readonly displaced: readonly {
        readonly section: string;
        readonly slot: string;
        readonly room: string | null;
        readonly fixed: boolean;
        readonly reasons: readonly string[];
    }[];
    readonly required_matches: readonly { readonly source: string; readonly targets: readonly string[] }[];
}

export interface SolveStatus {
    readonly coverage: CoverageReport | null;
    readonly run: { readonly id: string };
    readonly phase: string;
    readonly elapsed_ms: number;
    readonly memory_bytes: number;
    readonly peak_memory_bytes: number;
    readonly completed_priority: number | null;
    readonly current_priority: number | null;
    readonly probe_hallpasses: number | null;
    readonly sat_variables: number;
    readonly sat_clauses: number;
    readonly proven_score_prefix: readonly number[];
    readonly limits: {
        readonly seconds: number;
        readonly memory_bytes: number;
        readonly engine: SolverSettings["engine"];
    } | null;
    readonly detail: string;
    readonly best_score: readonly number[];
    readonly terminal: boolean;
    readonly candidate: { readonly edits: readonly PlacementEdit[]; readonly score_delta: readonly number[] } | null;
    readonly staged?: boolean;
}

export type Principal = { account: string; actingRole?: "college-admin" };
export interface Simulation {
    draft: Draft;
    decision: CommitPreview;
    projection(): { data: Dataset; violations: NonNullable<ScoreReport>["violations"] };
}
export interface Session {
    issueDependent(seconds:number, grants?:readonly string[]):Promise<string>;
    dependents():Promise<DependentInfo[]>;
    revokeDependent(id:string):Promise<void>;
    sendProposal(account:string,payload:string):Promise<boolean>;
    listenProposals(signal:AbortSignal):AsyncGenerator<string>;
    resolved(): DraftChanges;
    simulate(input: DraftChanges | readonly InputWrite[], placements: readonly PlacementEdit[], initialize: boolean, principal?: Principal): Simulation;
    adopt(draft: Draft): void;
    dataset(draft: boolean): Dataset;
    readonly revision: number;
    readonly root: string;
    readonly account: string | null;
    readonly actingRole: "college-admin" | undefined;
    readonly scope: Scope;
    readonly connection: ConnectionState;
    summary(): Summary;
    scopes(): readonly Scope[];
    selectScope(scope: Scope): void;
    inputs<K extends InputKind>(kind: K): readonly InputRow<K>[];
    watchInputs<K extends InputKind>(kind: K, listener: (rows: readonly InputRow<K>[]) => void): Unsubscribe;
    timetable(): Timetable;
    watchTimetable(listener: (view: Timetable) => void): Unsubscribe;
    workloads(): readonly FacultyWorkload[];
    lints(): readonly Lint[];
    watchLints(listener: (rows: readonly Lint[]) => void): Unsubscribe;
    inspect(query: Query): readonly Inspection[];
    watchInspection(query: Query, listener: (rows: readonly Inspection[]) => void): Unsubscribe;
    subscribe(listener: (event: SessionEvent) => void): Unsubscribe;
    calendar(): Calendar | null;
    policy(): PolicyState | null;
    submissionHistory(): readonly SubmissionEvent[];
    allowsAction(action: string, resourceKey: string, actor?: string, admin?: boolean): boolean;
    meetingSelector(ref: { meetingId: string } | { joinId: string }, local?: boolean): string | undefined;
    readInput(ref: InputRef, local?:boolean): InputValue | undefined;
    editInput(write: InputWrite): Promise<WriteResult>;
    editInputs(writes: readonly InputWrite[]): Promise<WriteResult>;
    begin(): void;
    preview(): DraftPreview | null;
    reviewDraft(): CommitPreview | null;
    draftReports(): DraftReports;
    destinations(meeting: string, local?: boolean): readonly Destination[];
    score(local?:boolean): ScoreReport | null;
    reviewMove(edit: PlacementEdit & {paired?: Destination["paired"]}): PlacementReview;
    reviewPlacement(edits: readonly PlacementEdit[], initialize?: boolean, options?: { readonly forSolve?: boolean }): PlacementReview;
    stagePlacement(review: PlacementReview): void;
    refreshPlacement(): Promise<readonly PlacementDraftEntry[]>;
    watchSolvers(signal?: AbortSignal): AsyncIterable<readonly SolverWorker[]>;
    startSolve(request: SolveRequest): Promise<string>;
    watchSolve(id: string, signal?: AbortSignal, autoStage?: boolean): AsyncIterable<SolveStatus>;
    cancelSolve(id: string): Promise<void>;
    reviewPolicy(changes: readonly PolicyChange[]): Promise<PolicyReview>;
    applyPolicy(review: PolicyReview): Promise<string>;
    setPassword(account: string, password: string | null): Promise<void>;
    refresh(ref?: InputRef): Promise<readonly DraftEntry[]>;
    commit(): Promise<WriteResult>;
    rollback(ref?: InputRef): void;
    logout(): Promise<void>;
    close(): void;
}

class ClientSession implements Session {
    private readonly data = new Dataset();
    private inspection?: InspectionIndex;
    private get index() { return this.inspection ??= new InspectionIndex(this.data); }
    private readonly listeners = new Set<(event: SessionEvent) => void>();
    private readonly views = new Set<() => void>();
    private selected: Scope = { level: "college" };
    private state: ConnectionState = { phase: "ready" };
    private dependent?: DependentInfo;
    private verifiedAccount: string | undefined;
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
    ) {
        this.publishedRoot = cache.root();
        this.data.apply(JSON.parse(cache.entries()) as Delta[]);
        this.inspection = undefined;
    }

    static async open(endpoint: string, signal?: AbortSignal, credentials?: Credentials, remember?: LoginStorage): Promise<Session> {
        const abort = new AbortController();
        const transport = new Transport(endpoint, abort.signal, remember);
        const cancel = () => abort.abort();
        signal?.throwIfAborted();
        signal?.addEventListener("abort", cancel, { once: true });
        let cache: Cache | undefined;
        try {
            if (credentials && "dependent" in credentials) {
                if (remember || !/^[A-Za-z0-9+/]{43}=$/.test(credentials.dependent)) throw Error("Expected a temporary session without storage");
                transport.authorize(Uint8Array.from(atob(credentials.dependent),c=>c.charCodeAt(0)));
            } else if (credentials) {
                const token = decode_session(await transport.call("Login", encode_login(credentials.account, credentials.password)));
                transport.authorize(token, credentials.actingRole);
            } else {
                transport.restore();
            }
            cache = new Cache(await transport.call("BulkLoad"));
            abort.signal.throwIfAborted();
            const session = new ClientSession(abort, transport, cache);
            await session.refreshIdentity();
            abort.signal.throwIfAborted();
            if (credentials && "dependent" in credentials && !session.dependent)
                throw Error("Invalid or expired dependent session");
            if (credentials) transport.remember();
            if (session.actor && !session.actingRole) {
                if (session.data.values("faculty").some(f => f.name === session.actor)) {
                    session.selected = {level: "faculty", faculty: session.actor};
                }
            }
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

    private get identity() { return this.abort.signal.aborted ? undefined : this.transport.identity; }
    private get actor() { return this.identity && (!this.dependent || this.dependent.expires_at * 1000 > Date.now()) ? this.verifiedAccount : undefined; }
    get account(): string | null { return this.actor ?? null; }
    get actingRole() { return this.identity?.actingRole; }

    calendar(): Calendar | null { return structuredClone(this.data.values("term")[0] ?? null); }
    policy(): PolicyState | null { return structuredClone(this.data.values("authorization")[0] ?? null); }
    submissionHistory(): readonly SubmissionEvent[] {
        return structuredClone(this.data.values("submission_history")[0]?.events ?? []);
    }

    allowsAction(action: string, resourceKey: string, actor?:string, admin=this.identity?.actingRole === "college-admin"): boolean {
        const principal = actor ?? this.actor;
        if (!actor && this.dependent && resourceKey.startsWith("account/")) return false;
        return !!principal && !this.abort.signal.aborted &&
            this.cache.allows_action(principal, admin, action, resourceKey, !actor && this.dependent?.restricted ? this.dependent.grants : undefined);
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

    inputs<K extends InputKind>(kind: K): InputRow<K>[] { return this.index.inputs(this.selected, kind); }

    watchInputs<K extends InputKind>(kind: K, listener: (rows: readonly InputRow<K>[]) => void): Unsubscribe {
        return this.watchRows(() => this.inputs(kind), listener);
    }

    timetable(): Timetable { return this.index.timetable(this.selected); }

    watchTimetable(listener: (view: Timetable) => void): Unsubscribe {
        return this.watchRows(() => this.timetable(), listener);
    }

    workloads(): FacultyWorkload[] { return this.index.workloads(this.selected); }
    lints(): Lint[] { return this.index.lints(this.selected); }

    watchLints(listener: (rows: readonly Lint[]) => void): Unsubscribe {
        return this.watchRows(() => this.lints(), listener);
    }

    inspect(query: Query): Inspection[] { return this.index.inspect(this.selected, query); }

    watchInspection(query: Query, listener: (rows: readonly Inspection[]) => void): Unsubscribe {
        this.abort.signal.throwIfAborted();
        const captured = { kind: query.kind, terms: [...query.terms ?? []] };
        return this.watchRows(() => this.inspect(captured), listener);
    }

    private watchRows<T>(read: () => T, listener: (rows: T) => void): Unsubscribe {
        this.abort.signal.throwIfAborted();
        let previous: string | undefined;
        const publish = () => {
            const rows = read();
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

    meetingSelector(ref: { meetingId: string } | { joinId: string }, local = true): string | undefined {
        const dataset = this.dataset(local);
        return "meetingId" in ref
            ? dataset.values("section_meeting").find(row => row.meeting_id === ref.meetingId)?.code
            : dataset.values("prepared_join", true).find(row => row.id === ref.joinId)?.schedule;
    }

    readInput(ref: InputRef, local=true): InputValue | undefined {
        const value = local ? this.staged(ref) : this.lookup(ref);
        return structuredClone(value);
    }

    begin(): void {
        this.abort.signal.throwIfAborted();
        if (this.draft) throw new Error("An edit draft is already open.");
        this.draft = new Draft("batch", this.term());
        this.publishDraft();
    }

    async editInput(write: InputWrite): Promise<WriteResult> {
        return this.editInputs([write]);
    }

    async editInputs(writes: readonly InputWrite[]): Promise<WriteResult> {
        this.abort.signal.throwIfAborted();
        const existing = this.draft;
        const draft = existing ? (writes.length > 1 ? existing.withPlacement([], this.assignment, false) : existing) : new Draft("single", this.term());
        draft.requireOpen();
        if (existing?.mode === "single" && writes.some(write => !draft.has(write.ref))) {
            throw new Error("Resolve the pending single edit before editing another input.");
        }
        for (const write of writes) draft.stage(write, this.lookup);
        if (existing) this.draft = draft;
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

    async issueDependent(seconds:number,grants?:readonly string[]) {
        if (!Number.isInteger(seconds) || seconds < 1 || seconds > 1800 || grants?.length === 0)
            throw Error("Use 1–1800 seconds and omit grants for full access");
        const token = decode_session(await this.transport.call("IssueDependent",encode_dependent(seconds,grants?.slice() ?? [])));
        return btoa(String.fromCharCode(...token));
    }
    async dependents():Promise<DependentInfo[]> {
        return JSON.parse(decode_dependents(await this.transport.call("Dependents")));
    }
    async revokeDependent(id:string) {
        await this.transport.call("RevokeDependent",encode_revoke(id));
    }

    async sendProposal(account:string,payload:string) {
        const request = encode_proposal(account,new TextEncoder().encode(payload));
        return decode_delivery(await this.transport.call("Send",request));
    }
    async *listenProposals(signal:AbortSignal) {
        const decoder = new TextDecoder();
        for await (const bytes of this.transport.proposals(signal)) yield decoder.decode(decode_proposal(bytes));
    }

    resolved() { return this.activeDraft().resolved(); }

    simulate(input: DraftChanges | readonly InputWrite[], placements: readonly PlacementEdit[], initialize: boolean, principal?: Principal): Simulation {
        this.abort.signal.throwIfAborted();
        let draft: Draft;
        if (!Array.isArray(input)) {
            draft = Draft.restore(this.term(), input as DraftChanges, this.lookup, this.assignment);
        } else {
            const base = new Draft("batch", this.term());
            for (const write of input as readonly InputWrite[]) base.stage(write,this.lookup);
            const edits = placements.map(edit => ({...edit, section:this.activity(edit.section,base)}));
            draft = base.withPlacement(edits,this.assignment,initialize,this.lookup);
        }
        if (draft.empty) throw Error("Empty proposal");
        const bytes = encode_commit(draft.term, new Uint8Array([1]), draft.changes());
        const decision = this.previewCommit(bytes, false, principal);
        return {draft,decision,projection:() => {
            const data = new Dataset();
            data.apply(JSON.parse(this.cache.draft_entries(bytes)));
            const score: ScoreReport | null = data.values("placement").length ? JSON.parse(this.cache.score_report(bytes)) : null;
            return {data, violations:score?.violations ?? []};
        }};
    }

    adopt(draft: Draft) {
        this.abort.signal.throwIfAborted();
        if (this.draft) throw Error("An edit draft is already open.");
        this.draft = draft;
        this.publishDraft();
    }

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

    private activity(key: string, draft: Draft | null | undefined = this.draft): string {
        const read = (ref: InputRef) => draft ? draft.value(ref, this.lookup) : this.lookup(ref);
        const match = /^(.*)(\.\d+)$/.exec(key);
        const listing = read({kind:"section",key:match?.[1] ?? key});
        if (!match) {
            if (listing?.kind === "section") throw new Error("Select a numbered meeting for " + key);
            return key;
        }
        const link = read({kind:"section_meeting",key});
        return link?.kind === "section_meeting" && !link.value.contained ? link.value.meeting : key;
    }

    private placementDraft(): Uint8Array | undefined {
        this.abort.signal.throwIfAborted();
        this.draft?.requireOpen();
        return this.draft && !this.draft.empty
            ? encode_commit(this.draft.term, new Uint8Array([1]), this.draft.changes()) : undefined;
    }

    get root() { return this.publishedRoot; }
    get revision() { return this.draftRevision; }
    dataset(local: boolean) {
        const bytes = local && this.placementDraft();
        if (!bytes) return this.data;
        const result = new Dataset();
        result.apply(JSON.parse(this.cache.draft_entries(bytes)));
        return result;
    }
    draftReports(): DraftReports {
        const draft = this.placementDraft();
        let index = this.index;
        if (draft) {
            const data = new Dataset();
            data.apply(JSON.parse(this.cache.draft_entries(draft)) as Delta[]);
            index = new InspectionIndex(data);
        }
        return { timetable: index.timetable(this.selected), workloads: index.workloads(this.selected), lints: index.lints(this.selected) };
    }

    destinations(meeting: string, local=true): Destination[] {
        if (local && this.preview()?.entries.some(e => e.destination)) throw new Error("Finish renames before exploring destinations.");
        const draft = local ? this.placementDraft() : undefined;
        return JSON.parse(this.cache.destinations(this.activity(meeting, local ? this.draft : null), draft)) as Destination[];
    }

    score(local=true): ScoreReport | null {
        const draft = local ? this.placementDraft():undefined;
        if (!this.data.values("placement").length && !(local && this.preview()?.initializesPlacement)) return null;
        return JSON.parse(this.cache.score_report(draft)) as ScoreReport;
    }

    reviewMove(edit: PlacementEdit & {paired?: Destination["paired"]}): PlacementReview {
        const draft = this.placementDraft();
        let edits: readonly PlacementEdit[];
        try {
            edits = JSON.parse(this.cache.propose_move(this.activity(edit.section), edit.slot ?? undefined, edit.room ?? undefined, draft,edit.paired?.[1])) as readonly PlacementEdit[];
        } catch (error) {
            return { root: this.publishedRoot, edits: [structuredClone(edit)], decision: { status: "invalid", message: String(error) } };
        }
        return this.reviewPlacement(edits, this.summary().placement === "absent");
    }

    reviewPlacement(
        edits: readonly PlacementEdit[],
        initialize = false,
        options?: { readonly forSolve?: boolean },
    ): PlacementReview {
        this.abort.signal.throwIfAborted();
        const original = this.draft;
        edits = edits.map(edit => ({...edit, section: this.activity(edit.section)}));
        const draft = (original ?? new Draft("batch", this.term())).withPlacement(edits, this.assignment, initialize, this.lookup);
        const request = encode_commit(draft.term, new Uint8Array([1]), draft.changes());
        const decision = this.previewCommit(request, options?.forSolve ?? false);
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

    private draftRevision = 0;
    private readonly solveCaptures = new Map<string, { root: string; revision: number; liveOverDraft: boolean }>();

    async *watchSolvers(signal?: AbortSignal): AsyncGenerator<readonly SolverWorker[]> {
        for await (const bytes of this.transport.solverStream("Workers", undefined, signal)) {
            yield (JSON.parse(decode_worker_directory(bytes)) as { workers: SolverWorker[] }).workers;
        }
    }

    async startSolve(request: SolveRequest): Promise<string> {
        this.abort.signal.throwIfAborted();
        if (!this.identity) throw new Error("Sign in before starting a solve.");
        const draft = this.draft;
        if (request.source === "draft") {
            if (!draft) throw new Error("Open a draft before solving on pending edits.");
            draft.requireOpen();
        }
        const capture = {
            root: this.publishedRoot, revision: this.draftRevision,
            liveOverDraft: request.source === "live" && !!draft,
        };
        const draftBytes = encode_commit(this.term(), crypto.getRandomValues(new Uint8Array(16)),
            request.source === "draft" ? draft!.changes() : "[]");
        const bytes = this.cache.encode_start_solve(draftBytes, request.worker, (request.sections ?? []).map(key => this.activity(key, request.source === "draft" ? draft : null)),
            request.personal ?? false, JSON.stringify({
                engine: request.settings.engine, improve: request.settings.improve ?? false,
                dfs_depth: request.settings.dfsDepth ?? 0,
                seconds: request.settings.seconds, memory_bytes: request.settings.memoryBytes,
                stop_after_priority: request.settings.stopAfterPriority ?? null,
                minimum_hallpasses: request.settings.minimumHallpasses ?? {},
            }));
        let response: Uint8Array;
        try {
            response = await this.transport.call("Start", bytes);
        } catch (error) {
            if (error instanceof RpcError || this.abort.signal.aborted) throw error;
            response = await this.transport.call("Start", bytes);
        }
        const id = decode_solve_id(response);
        this.solveCaptures.set(id, capture);
        return id;
    }

    async *watchSolve(id: string, signal?: AbortSignal, autoStage?: boolean): AsyncGenerator<SolveStatus> {
        for await (const bytes of this.transport.solverStream("Watch", encode_solve_id(id), signal)) {
            const status = JSON.parse(decode_solve_status(bytes)) as SolveStatus;
            const capture = this.solveCaptures.get(id);
            if (!status.terminal || !capture) {
                yield status;
                continue;
            }
            this.solveCaptures.delete(id);
            let staged = false;
            if (autoStage !== false && status.candidate && !capture.liveOverDraft && capture.root === this.publishedRoot
                && capture.revision === this.draftRevision) {
                const initialize = this.summary().placement === "absent" && !this.draft?.hasPlacement;
                const review = this.reviewPlacement(status.candidate.edits, initialize);
                if (review.decision.status === "accepted") {
                    this.stagePlacement(review);
                    staged = true;
                }
            }
            yield { ...status, staged };
        }
    }

    async cancelSolve(id: string): Promise<void> {
        await this.transport.call("Cancel", encode_solve_id(id));
    }

    async reviewPolicy(changes: readonly PolicyChange[]): Promise<PolicyReview> {
        this.abort.signal.throwIfAborted();
        if (!this.identity || !changes.length) throw new Error("An authenticated session and policy changes are required.");
        const root = this.publishedRoot;
        const before = this.policy();
        if (!before) throw Error("Missing verified policy state");
        const reviewedChanges = structuredClone(changes);
        const request = this.cache.encode_policy(
            this.term(), crypto.getRandomValues(new Uint8Array(16)), encodePolicyChanges(reviewedChanges),
        );
        const bytes = await this.transport.call("Preview", request);
        const result = JSON.parse(decode_policy_review(bytes)) as PolicyState;
        const review: PolicyReview = { root, changes: reviewedChanges, result, revocations: revocations(before, result) };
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

    private previewCommit(request: Uint8Array, deferScore = false, principal?: Principal): CommitPreview {
        this.abort.signal.throwIfAborted();
        const actor = principal ? principal.account : this.actor;
        if (!actor) return { status: "denied" };
        return JSON.parse(this.cache.preview_transaction(
            actor, (principal ? principal.actingRole : this.actingRole) === "college-admin", request, deferScore, !principal && this.dependent?.restricted ? this.dependent.grants : undefined,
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
                (error.code === 3 || error.code === 10 || (!retrying && (error.code === 9 || error.code === 7 || error.code === 16)));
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

    async logout(): Promise<void> {
        try {
            this.transport.forget();
            if (this.identity) await this.transport.call("Logout");
        } finally {
            this.close();
        }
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
        this.draftRevision++;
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
                if (error instanceof RpcError && error.code === 9 && message.startsWith("Upgrade required")) {
                    this.setConnection({phase:"upgrade-required",message});
                    break;
                }
                this.setConnection({ phase: "reconnecting", message });
                if (!signal.aborted) await pause(Math.min(250 * 2 ** failures++, 5_000), signal);
            }
        }
    }

    private async refreshIdentity(): Promise<void> {
        if (!this.identity) return;
        try {
            const bytes = await this.transport.call("WhoAmI");
            this.dependent = JSON.parse(decode_dependent(bytes)) ?? undefined;
            if (this.dependent && this.identity) this.transport.authorize(this.identity.token,this.dependent.administrator ? "college-admin" : undefined);
            this.verifiedAccount = decode_identity(bytes, this.cache.root()) ?? undefined;
        } catch (error) {
            this.verifiedAccount = undefined;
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
        this.inspection = undefined;
        this.publishedRoot = this.cache.root();
        this.emit({ type: "update", summary: this.summary(), changes: deltas.map(({ path, before, after }) => ({
            action: before ? (after ? "changed" : "removed") : "added",
            record: Object.keys(after ?? before ?? {})[0],
            location: path.join(" / ").replaceAll("\0", " · "),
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
