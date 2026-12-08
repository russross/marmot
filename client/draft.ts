import { buildInput, identity, inputLabel, sameInput, type InputRef, type InputValue, type InputWrite } from "./inputs";

export interface DraftEntry {
    readonly ref: InputRef;
    readonly destination?: InputRef;
    readonly before?: InputValue;
    readonly after?: InputValue;
    readonly current?: InputValue;
    readonly stale: boolean;
    readonly destinationOccupied: boolean;
}

export interface DraftPreview {
    readonly mode: "batch" | "single";
    readonly state: "open" | "refreshing" | "submitting" | "outcome-unknown";
    readonly entries: readonly DraftEntry[];
}

export type WriteResult = { readonly status: "staged" | "unchanged" } |
    { readonly status: "saved"; readonly root: string };

interface Entry {
    ref: InputRef;
    destination?: InputRef;
    before?: InputValue;
    after?: InputValue;
}
type Lookup = (ref: InputRef) => InputValue | undefined;

export class Draft {
    private readonly entries = new Map<string, Entry>();
    state: DraftPreview["state"] = "open";
    request?: Uint8Array;

    constructor(readonly mode: DraftPreview["mode"], readonly term: string) {}

    view(lookup: Lookup): DraftPreview {
        return {
            mode: this.mode, state: this.state,
            entries: structuredClone([...this.entries.values()].map((entry) => {
                const current = lookup(entry.ref);
                const destinationOccupied = !!entry.destination && !!lookup(entry.destination);
                return { ...entry, current, stale: destinationOccupied || !sameInput(current, entry.before), destinationOccupied };
            })),
        };
    }

    get empty(): boolean { return this.entries.size === 0; }

    has(ref: InputRef): boolean { return this.entries.has(identity(ref)); }

    requireOpen(): void {
        if (this.state === "refreshing") throw new Error("A before-value refresh is in progress.");
        if (this.state === "submitting") throw new Error("A commit is in progress.");
        if (this.state === "outcome-unknown") throw new Error("The last commit outcome is unknown. Retry commit to resolve it.");
    }

    value(ref: InputRef, lookup: Lookup): InputValue | undefined {
        const entry = this.entries.get(identity(ref));
        return entry ? entry.after : lookup(ref);
    }

    stage(write: InputWrite, lookup: Lookup,
        checkScope: (ref: InputRef, before?: InputValue, after?: InputValue) => void): void {
        this.requireOpen();
        const id = identity(write.ref);
        const entry = this.entries.get(id);
        const before = entry ? entry.before : lookup(write.ref);
        const previous = entry ? entry.after : before;
        if (write.action === "add" ? !!previous : !previous) {
            throw new Error(`${inputLabel(write.ref)} ${previous ? "already exists" : "does not exist"}.`);
        }

        // A rename reserves both natural keys. Continue editing the desired
        // value by the original key until the server applies the cascade.
        const after = write.action === "delete" ? undefined : buildInput(write, previous, entry?.destination);
        let destination: InputRef | undefined;
        if (after) {
            const target = write.action === "rename" ? { ...write.ref, key: write.to } : entry?.destination;
            if (target && identity(target) !== id) destination = target;
        }
        checkScope(write.ref, before ?? previous, after);
        const reserved = new Set([id, ...(destination ? [identity(destination)] : [])]);
        for (const [key, other] of this.entries) {
            if (key !== id && (reserved.has(key) || (other.destination && reserved.has(identity(other.destination))))) {
                throw new Error("The edit overlaps another draft key or rename destination.");
            }
        }
        if (destination && identity(destination) !== (entry?.destination && identity(entry.destination)) && lookup(destination)) {
            throw new Error(`${inputLabel(destination)} already exists.`);
        }
        // Renaming a pending create changes its destination create only. Keep
        // an expected absence at that key, and drop the old unsaved key.
        if (destination && !before) {
            this.entries.delete(id);
            this.entries.set(identity(destination), { ref: destination, after });
        } else if (sameInput(before, after)) {
            this.entries.delete(id);
        } else {
            this.entries.set(id, { ref: { ...write.ref }, before, after, destination });
        }
    }

    refresh(lookup: Lookup, ref: InputRef | undefined, checkScope: (entry: DraftEntry) => void): readonly DraftEntry[] {
        this.requireOpen();
        const changes = this.view(lookup).entries.filter((entry) => !ref || identity(entry.ref) === identity(ref));
        if (ref && !changes.length) throw new Error(`No edit for ${inputLabel(ref)}.`);
        const refreshed = changes.filter((entry) => entry.stale);
        for (const entry of refreshed) {
            if (entry.current || entry.after) checkScope(entry);
            if (entry.destination && (entry.destinationOccupied || !entry.current)) {
                throw new Error(`Cannot refresh rename of ${inputLabel(entry.ref)} while its source is missing or destination is occupied.`);
            }
        }
        for (const entry of refreshed) {
            const id = identity(entry.ref);
            if (sameInput(entry.current, entry.after)) this.entries.delete(id);
            else this.entries.get(id)!.before = entry.current;
        }
        return refreshed;
    }

    discard(ref?: InputRef): void {
        this.requireOpen();
        if (!ref) this.entries.clear();
        else if (!this.entries.delete(identity(ref))) throw new Error(`No edit for ${inputLabel(ref)}.`);
    }

    changes(): string {
        const encode = (input?: InputValue) => input ? { value: { [input.kind]: input.value } } : null;
        return JSON.stringify([...this.entries.values()].map(({ before, after, destination }) => ({
            before: encode(before), after: encode(after), rename: !!destination,
        })));
    }
}
