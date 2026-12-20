import { sectionDetails, meetingOwner } from "./section";
import type { Records } from "./records";
import { fieldsFor, buildInput, identity, inputLabel, refOf, sameInput, type InputRef, type InputValue, type InputWrite } from "./inputs";

export interface DraftEntry {
    readonly ref: InputRef;
    readonly destination?: InputRef;
    readonly before?: InputValue;
    readonly after?: InputValue;
    readonly current?: InputValue;
    readonly stale: boolean;
    readonly destinationOccupied: boolean;
}

export interface PlacementEdit {
    readonly section: string;
    readonly slot: string | null;
    readonly room?: string | null;
}

export interface PlacementDraftEntry {
    readonly section: string;
    readonly guards?: readonly InputValue[];
    readonly before?: Records["assignment"];
    readonly after?: Records["assignment"];
    readonly current?: Records["assignment"];
    readonly stale: boolean;
}

type AssignmentLookup = (section: string) => Records["assignment"] | undefined;

function sameAssignment(a?: Records["assignment"], b?: Records["assignment"]): boolean {
    return a?.section === b?.section && a?.slot === b?.slot && a?.room === b?.room;
}

export interface DraftPreview {
    readonly mode: "batch" | "single";
    readonly state: "open" | "refreshing" | "submitting" | "outcome-unknown";
    readonly entries: readonly DraftEntry[];
    readonly placements: readonly PlacementDraftEntry[];
    readonly initializesPlacement: boolean;
}

export type WriteResult = { readonly status: "staged" | "unchanged" } |
    { readonly status: "saved"; readonly root: string };

export interface DraftChanges {
    entries: readonly Entry[];
    placements: readonly Omit<PlacementDraftEntry, "current" | "stale">[];
    initializesPlacement: boolean;
}

interface Entry {
    ref: InputRef;
    destination?: InputRef;
    before?: InputValue;
    after?: InputValue;
}
type Lookup = (ref: InputRef) => InputValue | undefined;

export class Draft {
    private readonly entries = new Map<string, Entry>();
    private readonly placements = new Map<string, Omit<PlacementDraftEntry, "current" | "stale">>();
    private initializesPlacement = false;
    solveMetadata?: Uint8Array;
    scoreReview?: { readonly delta: readonly number[]; readonly eligibility?: readonly number[] };
    state: DraftPreview["state"] = "open";
    request?: Uint8Array;

    constructor(readonly mode: DraftPreview["mode"], readonly term: string) {}

    view(lookup: Lookup, assignment: AssignmentLookup): DraftPreview {
        return {
            mode: this.mode, state: this.state, initializesPlacement: this.initializesPlacement,
            placements: structuredClone([...this.placements.values()].map((entry) => {
                const current = assignment(entry.section);
                return { ...entry, current, stale: !sameAssignment(current, entry.before) ||
                    (entry.guards ?? []).some(guard => !sameInput(guard, lookup(refOf(guard.kind, guard.value)))) };
            })),
            entries: structuredClone([...this.entries.values()].map((entry) => {
                const current = lookup(entry.ref);
                const destinationOccupied = !!entry.destination && !!lookup(entry.destination);
                return { ...entry, current, stale: destinationOccupied || !sameInput(current, entry.before), destinationOccupied };
            })),
        };
    }

    get hasPlacement(): boolean { return this.initializesPlacement || this.placements.size !== 0; }

    get empty(): boolean { return this.entries.size === 0 && !this.hasPlacement; }

    withPlacement(edits: readonly PlacementEdit[], lookup: AssignmentLookup, initialize: boolean, inputs?: Lookup): Draft {
        this.requireOpen();
        const candidate = new Draft(this.mode, this.term);
        for (const [key, entry] of this.entries) candidate.entries.set(key, { ...entry });
        for (const [key, entry] of this.placements) candidate.placements.set(key, entry);
        candidate.initializesPlacement = this.initializesPlacement || initialize;
        const seen = new Set<string>();
        for (const edit of edits) {
            if (!edit.section || seen.has(edit.section) || (edit.slot === null && edit.room != null)) {
                throw new Error("Each placement edit needs a unique section and a time slot for any room.");
            }
            seen.add(edit.section);
            const previous = candidate.placements.get(edit.section);
            const before = previous ? previous.before : lookup(edit.section);
            const after = edit.slot === null ? undefined : {
                section: edit.section, slot: edit.slot, room: edit.room ?? null,
            };
            if (sameAssignment(before, after)) candidate.placements.delete(edit.section);
            else {
                const guards = previous?.guards ?? (["meeting", "section_meeting"] as const)
                    .map(kind => inputs?.({kind, key:edit.section}))
                    .filter((record): record is InputValue => record !== undefined);
                candidate.placements.set(edit.section, { section: edit.section, before, after, guards });
            }
        }
        return candidate;
    }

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

    stage(write: InputWrite, lookup: Lookup): void {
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
        if (write.action === "add" && after?.kind === "meeting" && !("slots" in write.fields) && !("slot_tags" in write.fields)) {
            const meeting = after.value;
            const s = this.value({kind:"section",key:meetingOwner(meeting.code)},lookup);
            if (s?.kind === "section") {
                const course = this.value({kind:"course",key:s.value.course},lookup);
                const { defaultCore } = sectionDetails(s.value, course?.kind === "course" ? course.value : undefined, meeting);
                if (defaultCore && this.value({ kind: "slot_tag", key: defaultCore }, lookup)) meeting.slot_tags = [defaultCore];
            }
        }
        let destination: InputRef | undefined;
        if (after) {
            const target = write.action === "rename" ? { ...write.ref, key: write.to } : entry?.destination;
            if (target && identity(target) !== id) destination = target;
        }
        const reserved = new Set([id, ...(destination ? [identity(destination)] : [])]);
        for (const [key, other] of this.entries) {
            if (key !== id && (reserved.has(key) || (other.destination && reserved.has(identity(other.destination))))) {
                throw new Error("The edit overlaps another draft key or rename destination.");
            }
        }
        if (destination && identity(destination) !== (entry?.destination && identity(entry.destination)) && lookup(destination)) {
            throw new Error(`${inputLabel(destination)} already exists.`);
        }
        this.scoreReview = undefined;
        this.solveMetadata = undefined;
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

    refresh(lookup: Lookup, assignment: AssignmentLookup, ref: InputRef | undefined): readonly DraftEntry[] {
        this.requireOpen();
        const changes = this.view(lookup, assignment).entries.filter((entry) => !ref || identity(entry.ref) === identity(ref));
        if (ref && !changes.length) throw new Error(`No edit for ${inputLabel(ref)}.`);
        const refreshed = changes.filter((entry) => entry.stale);
        for (const entry of refreshed) {
            if (entry.destination && (entry.destinationOccupied || !entry.current)) {
                throw new Error(`Cannot refresh rename of ${inputLabel(entry.ref)} while its source is missing or destination is occupied.`);
            }
        }
        for (const entry of refreshed) {
            const id = identity(entry.ref);
            if (sameInput(entry.current, entry.after)) this.entries.delete(id);
            else this.entries.get(id)!.before = entry.current;
        }
        if (refreshed.length) {
            this.scoreReview = undefined;
            this.solveMetadata = undefined;
        }
        return refreshed;
    }

    refreshPlacement(lookup: AssignmentLookup, placementExists: boolean): readonly PlacementDraftEntry[] {
        this.requireOpen();
        const refreshed: PlacementDraftEntry[] = [];
        for (const entry of this.placements.values()) {
            const current = lookup(entry.section);
            if (sameAssignment(current, entry.before)) continue;
            refreshed.push({ ...entry, current, stale: true });
            if (sameAssignment(current, entry.after)) this.placements.delete(entry.section);
            else this.placements.set(entry.section, { ...entry, before: current });
        }
        if (placementExists) this.initializesPlacement = false;
        this.scoreReview = undefined;
        this.solveMetadata = undefined;
        return structuredClone(refreshed);
    }

    discard(ref?: InputRef): void {
        this.requireOpen();
        if (!ref) {
            this.entries.clear();
            this.placements.clear();
            this.initializesPlacement = false;
        }
        else if (!this.entries.delete(identity(ref))) throw new Error(`No edit for ${inputLabel(ref)}.`);
        this.scoreReview = undefined;
        this.solveMetadata = undefined;
    }

    resolved(): DraftChanges {
        this.requireOpen();
        return structuredClone({entries:[...this.entries.values()], placements:[...this.placements.values()],
            initializesPlacement:this.initializesPlacement});
    }

    static restore(term: string, changes: DraftChanges, lookup: Lookup, assignment: AssignmentLookup): Draft {
        const draft = new Draft("batch", term);
        for (const {ref, before, after, destination} of changes.entries) {
            if (!sameInput(before, lookup(ref))) throw Error("Changed input: " + inputLabel(ref));
            if (destination) draft.stage({action:"rename", ref, to:destination.key}, lookup);
            if (!after) {
                draft.stage({action:"delete", ref}, lookup);
                continue;
            }
            const keys = fieldsFor(ref);
            const fields = Object.fromEntries(Object.entries(after.value).filter(([k]) =>
                !Object.hasOwn(keys,k) && k !== "room_penalties" && k !== "listings"));
            draft.stage({action:before ? "edit" : "add", ref, fields} as InputWrite, lookup);
        }
        const edits = changes.placements.map(({section,before,after,guards}) => {
            if ((guards ?? []).some(guard => !sameInput(guard, lookup(refOf(guard.kind,guard.value))))) {
                throw Error("Changed meeting: " + section);
            }
            if (!sameAssignment(before, assignment(section))) throw Error("Changed assignment: " + section);
            return {section,slot:after?.slot ?? null,room:after?.room ?? null};
        });
        return draft.withPlacement(edits, assignment, changes.initializesPlacement, lookup);
    }

    changes(): string {
        const encode = (input?: InputValue) => input ? { value: { [input.kind]: input.value } } : null;
        const changes: { before: object | null; after: object | null; rename: boolean }[] = [...this.entries.values()].map(({ before, after, destination }) => {
            const encodeTarget = (input?: InputValue) => {
                if (!destination && input?.kind === "section_meeting" && before?.kind === "section_meeting" && before.value.meeting_id) {
                    return encode({kind:input.kind,value:{...input.value,code:`meeting-id:${before.value.meeting_id}`}});
                }
                if (!destination && input?.kind === "meeting" && before?.kind === "meeting" && before.value.join_id) {
                    return encode({kind:input.kind,value:{...input.value,code:`join-id:${before.value.join_id}`}});
                }
                return encode(input);
            };
            return {before:encodeTarget(before),after:encodeTarget(after),rename:!!destination};
        });
        if (this.initializesPlacement) changes.push({ before: null, after: { value: { placement: {} } }, rename: false });
        const guarded = new Set(this.entries.keys());
        for (const {destination} of this.entries.values()) {
            if (destination) guarded.add(identity(destination));
        }
        for (const { section, before, after, guards } of this.placements.values()) {
            for (const guard of guards ?? []) {
                const key = identity(refOf(guard.kind, guard.value));
                if (guarded.has(key)) continue;
                guarded.add(key);
                changes.push({before:encode(guard),after:encode(guard),rename:false});
            }
            const member = guards?.find(guard => guard.kind === "section_meeting" && guard.value.code === section);
            const id = member?.kind === "section_meeting" && (member.value.meeting === section || member.value.contained)
                ? member.value.meeting_id : undefined;
            const selector = id ? `meeting-id:${id}` : section;
            changes.push({
                before: before ? { value: { assignment: {...before, section:selector} } } : null,
                after: after ? { value: { assignment: {...after, section:selector} } } : null,
                rename: false,
            });
        }
        return JSON.stringify(changes);
    }
}
