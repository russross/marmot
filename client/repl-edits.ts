// Command grammar is local to the terminal. Parsed actions call the same
// typed methods a browser form uses, including grouped-record edits.
import { inputKinds, inputLabel, type CommitPreview, type DraftEntry, type InputKind, type InputRef, type InputWrite, type Session } from "./index";
import type { Records } from "./records";

type Parse = (values: string[]) => unknown;
type Field = { parse: Parse; usage: string };

function one(values: string[]): string {
    if (values.length !== 1) throw new Error("Supply one value for this field.");
    return values[0];
}

function field(usage: string, parse: (value: string) => unknown, optional = false): Field {
    return { usage: usage + (optional ? "|-" : ""), parse: (values) => {
        const value = one(values);
        return optional && value === "-" ? null : parse(value);
    } };
}

const text = field("text", (value) => value);
const optionalText = field("text", (value) => value, true);
function number(value: string): number {
    if (!/^\d+(?:\.\d+)?$/.test(value) || !Number.isFinite(Number(value))) throw new Error("Expected a nonnegative number.");
    return Number(value);
}
function integer(value: string): number {
    const result = number(value);
    if (!Number.isInteger(result) || result > 0xffffffff) throw new Error("Expected a 32-bit unsigned integer.");
    return result;
}
const count = field("integer", integer);
const optionalCount = field("integer", integer, true);
const optionalNumber = field("number", number, true);
function bool(value: string): boolean {
    if (["yes", "true"].includes(value.toLowerCase())) return true;
    if (["no", "false"].includes(value.toLowerCase())) return false;
    throw new Error("Expected yes or no.");
}
const boolean = field("yes|no", bool);
const optionalBoolean = field("yes|no", bool, true);
function list(values: string[]): string[] {
    if (values.length === 1 && (values[0] === "-" || values[0] === "")) return [];
    const items = values.flatMap((value) => value.split(",").map((item) => item.trim()));
    if (items.some((item) => !item || item === "-")) throw new Error("Use '-' alone to clear a list.");
    return items;
}
const names = { usage: "key[,key...]|-", parse: list };

function days(value: string): number {
    const chars = [...value.toUpperCase()];
    if (!chars.length || chars.some((day) => !"MTWRFSU".includes(day))) throw new Error("Use day letters MTWRFSU.");
    return chars.reduce((mask, day) => mask | (1 << "MTWRFSU".indexOf(day)), 0);
}
function clock(value: string): number {
    const match = /^(\d?\d):(\d\d)$/.exec(value);
    if (!match) throw new Error("Expected 24-hour HH:MM time.");
    const hour = Number(match[1]), minute = Number(match[2]);
    if (hour > 24 || minute >= 60 || (hour === 24 && minute !== 0)) throw new Error("Invalid 24-hour time.");
    return hour * 60 + minute;
}

const preferenceSpecs = [
    ["day-off"], ["no-day-off"], ["same-day-off", "faculty"], ["spread"], ["back-to-back"],
    ["few-rooms"], ["avoid-slot", "slot"], ["avoid-rooms", "section", "tags"],
    ["avoid-times", "section", "tags"], ["same-pattern", "sections"],
    ["gap-min", "minutes"], ["gap-max", "minutes"], ["cluster-min", "minutes"], ["cluster-max", "minutes"],
] as const;

function request(spec: string): Records["preferences"]["requests"][number] {
    const [name, ...args] = spec.split("|");
    const index = preferenceSpecs.findIndex(([label]) => label === name);
    const expected: readonly string[] | undefined = preferenceSpecs[index];
    if (!expected || args.length !== expected.length - 1 || args.some((arg) => !arg)) {
        throw new Error("Invalid preference. Run help preferences for request forms.");
    }
    const entry = { kind: index + 1, section: null as string | null, slot: null as string | null,
        other_faculty: null as string | null, minutes: null as number | null, targets: [] as string[], effective_priority: null };
    for (const [n, type] of expected.slice(1).entries()) {
        const value = args[n];
        switch (type) {
            case "faculty": entry.other_faculty = value; break;
            case "slot": entry.slot = value; break;
            case "section": entry.section = value; break;
            case "minutes": entry.minutes = integer(value); break;
            case "tags": case "sections": entry.targets = list([value]); break;
        }
    }
    return entry;
}

// Tables define both accepted field names and field help. Repeated fields
// replace an unordered list or provide the displayed order for requests.
const fields: Record<InputKind, Record<string, Field>> = {
    department: {}, building: {}, program: { department: text },
    room: { building: text, capacity: count },
    slot: { days: field("MTWRFSU", days), start: field("HH:MM", clock), duration: count },
    room_tag: { rooms: names }, slot_tag: { slots: names },
    course: { department: text, title: text, prerequisites: names, corequisites: names,
        rotations: names, minimum_credits: optionalNumber, maximum_credits: optionalNumber, section_count_override: optionalCount,
        short_title: optionalText, description: optionalText, workload_credits: optionalNumber,
        minimum_contact_hours: optionalNumber, maximum_contact_hours: optionalNumber, schedule_type: optionalText,
        enrollment_classification: optionalText, delivery_method: optionalText, required_course: optionalBoolean,
        rotation_details: names, rotation_hiatus: optionalBoolean },
    section: { course: text, department: text, faculty: names, rooms: names, slots: names, room_tags: names,
        slot_tags: names, primary_section: optionalText, meeting_of: optionalText, shared_from: optionalText, requires_room: boolean,
        counts_toward_contact: optionalBoolean, participates_in_curriculum: optionalBoolean,
        attending_faculty: { usage: "inherit|name[,name...]|-", parse: values =>
            values.length === 1 && values[0] === "inherit" ? null : { names: list(values) } },
        overlaps: { usage: "faculty|other meeting|reason ...|-", parse: values =>
            values.length === 1 && values[0] === "-" ? [] : values.map(item => {
                const [faculty, other, reason, extra] = item.split("|");
                if (!faculty || !other || !reason || extra !== undefined) throw new Error("Expected faculty|other meeting|reason.");
                return {faculty, other, reason};
            }) },
        contact_hours: optionalNumber, schedule_type: optionalText, enrollment_classification: optionalText, delivery_method: optionalText,
        unscheduled: boolean, credit_hours: optionalNumber, campus: optionalText, workload_credits: optionalNumber,
        seats_capacity: optionalCount, waitlist_capacity: optionalCount },
    faculty: { department: text, employee_number: optionalText, phone: optionalText,
        minimum_workload_credits: optionalNumber, maximum_workload_credits: optionalNumber },
    availability: { blocked_slots: names, windows: { usage: "days@HH:MM-HH:MM[,window...]|-", parse: (values) => list(values).map((item) => {
        const [mask, range, extra] = item.split("@");
        const [start, end, tail] = range?.split("-") ?? [];
        if (!mask || !start || !end || extra || tail) throw new Error("Expected a window such as MWF@09:00-12:00.");
        return { days: days(mask), start: clock(start), end: clock(end) };
    }) } },
    preferences: { days: field("MTWRFSU|-", (value) => value === "-" ? 0 : days(value)),
        requests: { usage: "request (repeat in rank order)|-", parse: (values) =>
            values.length === 1 && values[0] === "-" ? [] : values.map(request) } },
    conflict_group: { priority: count, reduction: optionalCount, courses: names, sections: names, includes: names },
    anti_conflict: { priority: count, courses: names, sections: names },
};

const kindName = (value: string | undefined): InputKind | undefined => inputKinds.find((kind) =>
    kind === value?.toLowerCase().replaceAll("-", "_"));

function takeRef(args: readonly string[]): [InputRef, string[]] {
    const [name, first, ...rest] = args;
    const kind = kindName(name);
    if (!kind) throw new Error(`Choose an input type: ${inputKinds.join(", ")}.`);
    if (kind === "conflict_group") {
        const [program, key, ...tail] = rest;
        if (!first || !program || !key) throw new Error("Enter conflict_group DEPARTMENT PROGRAM NAME.");
        return [{ kind, key, department: first, program }, tail];
    }
    if (!first) throw new Error(`Enter the ${kind} key. Quote keys containing spaces.`);
    return [{ kind, key: first }, rest];
}

function requireEnd(args: readonly string[]): void {
    if (args.length) throw new Error(`Unexpected argument: ${args[0]}.`);
}

function patch(kind: InputKind, args: string[]): Record<string, unknown> {
    const grouped = new Map<string, string[]>();
    for (const arg of args) {
        const equals = arg.indexOf("=");
        if (equals < 1) throw new Error(`Expected field=value, got ${arg}.`);
        const name = arg.slice(0, equals).replaceAll("-", "_");
        if (!Object.hasOwn(fields[kind], name)) throw new Error(`Unknown ${kind} field ${name}. Run help ${kind}.`);
        const values = grouped.get(name) ?? [];
        values.push(arg.slice(equals + 1));
        grouped.set(name, values);
    }
    return Object.fromEntries([...grouped].map(([name, values]) => {
        try { return [name, fields[kind][name].parse(values)]; }
        catch (error) { throw new Error(`${name}: ${error instanceof Error ? error.message : String(error)}`); }
    }));
}

export const editHelp = {
    input: "input TYPE KEY · Show editable fields, including staged values.",
    add: "add TYPE KEY [field=value ...] · Create an input.",
    edit: "edit TYPE KEY field=value ... · Update the specified fields.",
    delete: "delete TYPE KEY · Remove an input.",
    rename: "rename TYPE KEY NEW_KEY · Rename an input using server cascades.",
    begin: "begin · Open an input batch. Edits outside a batch autocommit.",
    commit: "commit [preview | refresh [TYPE KEY]] · Save, preview, or replace captured before-values.",
    rollback: "rollback [TYPE KEY] · Discard the batch or one captured edit.",
};
type EditCommand = keyof typeof editHelp;

export function describeInput(request: string): string | undefined {
    const kind = kindName(request);
    if (!kind) return;
    const parts = Object.entries(fields[kind]).map(([name, { usage }]) => `${name}=${usage}`);
    let help = (kind === "conflict_group" ? "conflict_group DEPARTMENT PROGRAM NAME" : `${kind} KEY`)
        + (parts.length ? "\n  " + parts.join("\n  ") : "\n  No editable fields.");
    if (kind === "preferences") help += "\n  Request forms: " + preferenceSpecs.map((spec) => spec.join("|")).join(", ");
    return help;
}

function describe(entry: DraftEntry): void {
    const verb = entry.destination ? "rename" : !entry.before ? "add" : !entry.after ? "delete" : "edit";
    console.log(`  ${verb} ${inputLabel(entry.ref)}${entry.destination ? ` → ${entry.destination.key}` : ""}`
        + (entry.stale ? (entry.destinationOccupied ? " [stale: destination occupied]" : " [stale before]") : ""));
    if (entry.after) printFields(entry.before?.value, entry.after.value);
}

function printFields(before?: object, after?: object): void {
    const old = (before ?? {}) as Record<string, unknown>;
    const next = (after ?? {}) as Record<string, unknown>;
    for (const name of new Set([...Object.keys(old), ...Object.keys(next)])) {
        const previous = JSON.stringify(old[name]), value = JSON.stringify(next[name]);
        if (previous === value || (!before && (value === "null" || value === "[]"))) continue;
        console.log(`    ${name}: ${previous === undefined ? "" : previous + " → "}${value ?? "(absent)"}`);
    }
}

function decisionMessage(decision: CommitPreview): string | undefined {
    switch (decision.status) {
        case "accepted": return undefined;
        case "protected-score":
            return `Protected priority ${decision.priority} would worsen from ${decision.before} to ${decision.after}.`;
        case "denied": return decision.action && decision.resource
            ? `The current policy denies ${decision.action} on ${decision.resource}.`
            : "The current policy rejects these edits.";
        case "conflict": return "The draft has stale before-values.";
        case "personal-score":
        case "invalid": return decision.message;
    }
}

export async function runEdit(session: Session, command: string, args: string[]): Promise<boolean> {
    if (!Object.hasOwn(editHelp, command)) return false;
    switch (command as EditCommand) {
        case "begin":
            requireEnd(args);
            session.begin();
            console.log("Batch opened.");
            break;
        case "commit": {
            const [mode, ...rest] = args;
            if (mode === "preview") {
                requireEnd(rest);
                const preview = session.preview();
                if (!preview || (!preview.entries.length && !preview.placements.length && !preview.initializesPlacement)) {
                    console.log("No pending edits.");
                } else {
                    console.log(`${preview.entries.length + preview.placements.length} pending edits · ${preview.state}`);
                    for (const entry of preview.entries) describe(entry);
                    if (preview.initializesPlacement) console.log("  Create first placement");
                    for (const entry of preview.placements) {
                        const destination = entry.after ? [entry.after.slot, entry.after.room].filter(Boolean).join(" / ") : "unplaced";
                        console.log(`  ${entry.section} → ${destination}${entry.stale ? " [stale before]" : ""}`);
                    }
                    const decision = session.reviewDraft();
                    if (decision) {
                        const reason = decisionMessage(decision);
                        if (reason !== undefined) console.log(reason);
                        if (decision.status === "accepted" && decision.score_delta) {
                            const changes = decision.score_delta.flatMap((delta, priority) => delta
                                ? [`${priority} ${delta > 0 ? "+" : ""}${delta}`] : []);
                            console.log(changes.length ? `  Score changes by priority · ${changes.join(", ")}` : "  Score unchanged");
                        }
                    }
                }
            } else if (mode === "refresh") {
                const [ref, tail] = rest.length ? takeRef(rest) : [undefined, []] as const;
                requireEnd(tail);
                const refreshed = await session.refresh(ref);
                if (!refreshed.length) console.log("No stale before-values to refresh.");
                for (const entry of refreshed) {
                    console.log(`Refreshed ${inputLabel(entry.ref)}`);
                    printFields(entry.before?.value, entry.current?.value);
                }
            } else {
                requireEnd(args);
                const result = await session.commit();
                console.log(result.status === "saved" ? "Saved." : "No changes.");
            }
            break;
        }
        case "rollback": {
            const [ref, rest] = args.length ? takeRef(args) : [undefined, []] as const;
            requireEnd(rest);
            session.rollback(ref);
            console.log(ref ? `Withdrew ${inputLabel(ref)}.` : "Draft discarded.");
            break;
        }
        case "input": {
            const [ref, rest] = takeRef(args);
            requireEnd(rest);
            const value = session.readInput(ref);
            if (!value) console.log("Input absent.");
            else {
                console.log(inputLabel(ref));
                for (const [name, field] of Object.entries(value.value)) {
                    if (Object.hasOwn(fields[ref.kind], name)) console.log(`  ${name}=${JSON.stringify(field)}`);
                }
            }
            break;
        }
        case "add": case "edit": case "delete": case "rename": {
            const [ref, rest] = takeRef(args);
            let write: InputWrite;
            if (command === "delete") {
                requireEnd(rest);
                write = { action: "delete", ref };
            } else if (command === "rename") {
                const [to, ...tail] = rest;
                if (!to) throw new Error("Enter the new key.");
                requireEnd(tail);
                write = { action: "rename", ref, to };
            } else {
                if (command === "edit" && !rest.length) throw new Error("Supply at least one field=value.");
                // The kind-specific table checked each field before dispatch.
                write = { action: command, ref, fields: patch(ref.kind, rest) } as InputWrite;
            }
            const result = await session.editInput(write);
            console.log(result.status === "saved" ? "Saved." : result.status === "staged" ? "Staged." : "No changes.");
            break;
        }
    }
    return true;
}
