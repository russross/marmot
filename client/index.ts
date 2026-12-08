import init, { Cache, decode_root, encode_commit } from "./generated/marmot_browser.js";
import { Dataset, type Delta } from "./records";
import { InspectionIndex, type Inspection, type Query, type Scope } from "./inspection";
import { Draft, type DraftEntry, type DraftPreview, type WriteResult } from "./draft";
import { requireEdit } from "./edit-scope";
import { identity, refOf, sameInput, type InputRef, type InputValue, type InputWrite } from "./inputs";
import { RpcError, Transport } from "./transport";

export { inputKinds, inputLabel } from "./inputs";
export type { InputKind, InputPatch, InputRef, InputValue, InputWrite } from "./inputs";
export type { DraftEntry, DraftPreview, WriteResult } from "./draft";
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

/** Open a synchronized term session with a local input draft. */
export async function connect(endpoint: string, options: { signal?: AbortSignal } = {}): Promise<Session> {
    wasm ??= init().catch((error: unknown) => {
        wasm = undefined;
        throw error;
    });
    await wasm;
    return ClientSession.open(endpoint, options.signal);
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
    readInput(ref: InputRef): InputValue | undefined;
    editInput(write: InputWrite): Promise<WriteResult>;
    begin(): void;
    preview(): DraftPreview | null;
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
    private publishedRoot: string;
    private draft: Draft | null = null;
    private lastDraft: DraftPreview | null = null;
    private syncQueue: Promise<void> = Promise.resolve();

    private constructor(
        private readonly abort: AbortController,
        private readonly transport: Transport,
        private readonly cache: Cache,
    ) {
        this.publishedRoot = cache.root();
        this.data.apply(JSON.parse(cache.entries()) as Delta[]);
        this.index = new InspectionIndex(this.data);
    }

    static async open(endpoint: string, signal?: AbortSignal): Promise<Session> {
        const abort = new AbortController();
        const transport = new Transport(endpoint, abort.signal);
        const cancel = () => abort.abort();
        signal?.throwIfAborted();
        signal?.addEventListener("abort", cancel, { once: true });
        let cache: Cache | undefined;
        try {
            cache = new Cache(await transport.call("BulkLoad"));
            abort.signal.throwIfAborted();
            const session = new ClientSession(abort, transport, cache);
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
        requireEdit(this.selected, this.staged, ref, this.lookup(ref), value);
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
        draft.stage(write, this.lookup, (ref, before, after) => requireEdit(this.selected, this.staged, ref, before, after));
        if (existing?.mode === "batch") {
            this.publishDraft();
            return { status: "staged" };
        }
        if (!existing && draft.empty) return { status: "unchanged" };
        this.draft = draft;
        return this.commit();
    }

    preview(): DraftPreview | null {
        return this.draft?.view(this.lookup) ?? null;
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
            return draft.refresh(this.lookup, ref,
                (entry) => requireEdit(this.selected, this.staged, entry.ref, entry.current, entry.after));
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
        let request: Uint8Array;
        try {
            request = draft.request ?? encode_commit(draft.term, crypto.getRandomValues(new Uint8Array(16)), draft.changes());
        } catch (error) {
            this.publishDraft();
            throw new Error(String(error));
        }
        draft.request = request;
        draft.state = "submitting";
        this.publishDraft();
        let root: string;
        try {
            root = decode_root(await this.transport.call("Commit", request));
        } catch (error) {
            // An unavailable connection can leave the server's outcome
            // unknown. Freeze and retry the same idempotent request.
            const rejected = error instanceof RpcError && (error.code === 3 || error.code === 10);
            draft.state = rejected ? "open" : "outcome-unknown";
            if (rejected) draft.request = undefined;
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

    private async reconcile(): Promise<void> {
        const root = await this.transport.call("GetRoot");
        this.abort.signal.throwIfAborted();
        if (!this.cache.start(root)) return;

        let json: string;
        try {
            while (true) {
                const request = this.cache.request();
                if (!request.length) break;
                const nodes = await this.transport.call("GetNodes", request);
                this.abort.signal.throwIfAborted();
                this.cache.receive(nodes);
            }
            json = this.cache.finish();
        } catch (error) {
            if (!(error instanceof RpcError) || error.code !== 9) throw error;
            const snapshot = await this.transport.call("BulkLoad");
            this.abort.signal.throwIfAborted();
            json = this.cache.reload(snapshot);
        }

        const deltas = JSON.parse(json) as Delta[];
        if (!deltas.length) return;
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
