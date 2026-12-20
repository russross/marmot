import type { Records } from "./records";

export const inputKinds = [
    "department", "program", "building", "room", "slot", "room_tag", "slot_tag",
    "course", "section", "meeting", "section_meeting", "faculty", "availability", "preferences", "student_group", "conflict_group", "anti_conflict",
] as const;
export type InputKind = typeof inputKinds[number];
export type InputRef<K extends InputKind = InputKind> = { [T in K]: {
    readonly kind: T;
    readonly key: string;
} & (T extends "conflict_group" | "student_group" | "anti_conflict" ? { readonly department: string; readonly program: string } : object) }[K];
type KeyField<K extends InputKind> = K extends "course" | "section" | "meeting" | "section_meeting" ? "code"
    : K extends "availability" | "preferences" ? "faculty"
    : K extends "conflict_group" | "student_group" | "anti_conflict" ? "name" | "department" | "program" : "name";
export type InputPatch<K extends InputKind> = Partial<Omit<Records[K], KeyField<K> | "meeting_id" | "join_id" | "room_penalties" | "listings">>;

export type InputValue = { [K in InputKind]: { kind: K; value: Records[K] } }[InputKind];
export type InputWrite = {
    [K in InputKind]: { action: "add" | "edit"; ref: InputRef<K>; fields: InputPatch<K> };
}[InputKind] | { action: "delete"; ref: InputRef } | { action: "rename"; ref: InputRef; to: string };

export const renameKinds: readonly InputKind[] = [
    "department", "program", "building", "room", "slot", "room_tag", "slot_tag",
    "course", "section", "meeting", "faculty",
];

export function identity(ref: InputRef): string {
    const parts = ref.kind === "conflict_group" || ref.kind === "student_group" || ref.kind === "anti_conflict" ? [ref.department, ref.program, ref.key] : [ref.key];
    if (parts.some((part) => typeof part !== "string" || !part.trim() || part.includes("\0"))) {
        throw new Error("Enter a nonempty natural key.");
    }
    return JSON.stringify([ref.kind, ...parts]);
}

export function inputLabel(ref: InputRef): string {
    return ref.kind === "conflict_group" || ref.kind === "student_group" || ref.kind === "anti_conflict" ? `${ref.kind} ${ref.department} / ${ref.program} / ${ref.key}`
        : `${ref.kind} ${ref.key}`;
}

const nameField = (kind: InputKind): "code" | "faculty" | "section" | "name" => {
    switch (kind) {
        case "course": case "section": case "meeting": case "section_meeting": return "code";
        case "preferences": case "availability": return "faculty";
        default: return "name";
    }
};

export function refOf<K extends InputKind>(kind: K, value: Records[K]): InputRef<K> {
    // Field identifiers here are the same natural keys used by the service.
    const key = (value as Record<string, unknown>)[nameField(kind)] as string;
    return (kind === "conflict_group" || kind === "student_group" || kind === "anti_conflict"
        ? { kind, key, department: (value as Records["conflict_group" | "student_group" | "anti_conflict"]).department,
            program: (value as Records["conflict_group" | "student_group" | "anti_conflict"]).program }
        : { kind, key }) as InputRef<K>;
}

const defaults: { [K in InputKind]: Omit<Records[K], KeyField<K>> } = {
    department: {}, building: { display_name: null }, program: { department: "" },
    room: { building: "", capacity: 0, departments: [] },
    slot: { days: 0, start: 0, duration: 0 },
    room_tag: { rooms: [] }, slot_tag: { slots: [] },
    course: { department: "", title: "", prerequisites: [], corequisites: [], rotations: [],
        minimum_credits: null, maximum_credits: null, section_count_override: null, short_title: null, description: null,
        workload_credits: null, minimum_contact_hours: null, maximum_contact_hours: null, schedule_type: null,
        enrollment_classification: null, delivery_method: null, required_course: null, rotation_details: [], rotation_hiatus: null,
        planned: null, requested_sections: null, faculty_pool: [] },
    section: { allocations: [], course: "", faculty: [], unscheduled: false,
        contact_hours: null, schedule_type: null, enrollment_classification: null, delivery_method: null,
        enrollment_term: null, historical_enrollment: null,
        credit_hours: null, campus: null, workload_credits: null, seats_capacity: null, waitlist_capacity: null },
    meeting: { cross_listed: false, manager: null, join_id: null, rooms: [], slots: [], room_tags: [], slot_tags: [], requires_room: false, display_only: false,
        contact_hours: null, schedule_type: null, additional_faculty: [], effects: [], overlaps: [], room_exceptions: [], reason: "" },
    section_meeting: { contained: false, rooms: [], slots: [], room_tags: [], slot_tags: [], meeting_id: null, meeting: "", attending_faculty: null, counts_toward_contact: null, within_section: null,
        participates_in_curriculum: null, participates_in_matching: null, reason: "" },
    faculty: { department: "", employee_number: null, phone: null,
        first_name: null, middle_initial: null, last_name: null, position: null, releases: [],
        planned: null, minimum_workload_credits: null, maximum_workload_credits: null },
    availability: { windows: [], blocked_slots: [] },
    preferences: { days: 0, requests: [] },
    student_group: { description: null, headcount: null, enabled: true, priority: 0, requirements: [] },
    conflict_group: { description: null, priority: 0, reduction: null, courses: [], sections: [], includes: [] },
    anti_conflict: { section: "", priority: 0, courses: [], sections: [] },
};

const compareBytes = (a: string, b: string): number => {
    const aa = [...a], bb = [...b];
    for (let i = 0; i < Math.min(aa.length, bb.length); i++) {
        const difference = aa[i].codePointAt(0)! - bb[i].codePointAt(0)!;
        if (difference) return difference;
    }
    return aa.length - bb.length;
};

const sorted = (values: string[]) => [...new Set(values)].sort(compareBytes);

export function fieldsFor(ref: InputRef): object {
    return ref.kind === "conflict_group" || ref.kind === "student_group" || ref.kind === "anti_conflict" ? { name: ref.key, department: ref.department, program: ref.program }
        : { [nameField(ref.kind)]: ref.key };
}

export function buildInput(write: Exclude<InputWrite, { action: "delete" }>, previous: InputValue | undefined, existingDestination?: InputRef): InputValue {
    const { ref } = write;
    let dest = existingDestination ?? ref;
    if (write.action === "rename") {
        if (!renameKinds.includes(ref.kind)) throw new Error(`Cannot rename ${ref.kind}.`);
        if (write.to === dest.key) throw new Error("Choose a different key.");
        dest = { ...ref, key: write.to };
        identity(dest);
    }
    const kind = ref.kind;
    // The identity comes from the reference. A patch cannot introduce aliases
    // for fields or overwrite server-derived values.
    const keys = fieldsFor(dest);
    const fields = write.action === "rename" ? {} : structuredClone(write.fields);
    const initial = defaults[kind];
    for (const [name, value] of Object.entries(fields)) {
        if (!Object.hasOwn(initial, name) || Object.hasOwn(keys, name) || name === "meeting_id" || name === "join_id" || name === "room_penalties" || name === "listings" || value === undefined) {
            throw new Error(`Unknown or read-only ${kind} field: ${name}.`);
        }
    }
    const source = { ...initial, ...previous?.value, ...fields, ...keys };
    const result = { kind, value: source } as InputValue;
    if (result.kind === "section" && Object.hasOwn(fields, "faculty") && !Object.hasOwn(fields, "allocations")) {
        const {faculty, allocations} = result.value;
        result.value.allocations = allocations.filter(a => faculty.includes(a.faculty));
    }
    normalize(result);
    return result;
}

function normalize(input: InputValue): void {
    // Preserve the server's distinction between ordered preference requests
    // and semantic sets for drafts, no-op detection and preview.
    switch (input.kind) {
        case "course":
            for (const field of ["prerequisites", "corequisites", "rotations", "rotation_details", "faculty_pool"] as const) input.value[field] = sorted(input.value[field]);
            break;
        case "section":
            input.value.faculty = sorted(input.value.faculty);
            input.value.allocations = [...input.value.allocations].sort((a,b) => compareBytes(a.faculty,b.faculty));
            input.value.allocations.forEach(({faculty,credits}, i, shares) => {
                if (!input.value.faculty.includes(faculty) || shares[i - 1]?.faculty === faculty
                    || !Number.isFinite(credits) || credits < 0)
                    throw new Error("Each allocation needs a distinct assigned instructor and finite nonnegative credits.");
            });
            break;
        case "section_meeting":
            if (input.value.attending_faculty) input.value.attending_faculty = { names: sorted(input.value.attending_faculty.names) };
            break;
        case "meeting":
            input.value.effects = [...input.value.effects].sort((a,b) => compareBytes(a.faculty,b.faculty));
            input.value.overlaps = [...input.value.overlaps].sort((a,b) => compareBytes(a.faculty,b.faculty) || compareBytes(a.other,b.other));
            input.value.room_exceptions = [...input.value.room_exceptions].sort((a,b) => compareBytes(a.room,b.room) || compareBytes(a.other,b.other));
            for (const field of ["rooms", "slots", "additional_faculty", "room_tags", "slot_tags"] as const) input.value[field] = sorted(input.value[field]);
            break;
        case "room": input.value.departments = sorted(input.value.departments); break;
        case "student_group":
            if (!Number.isInteger(input.value.priority) || input.value.priority < 1 || input.value.priority > 9) {
                throw new Error("Enter an explicit student group priority from 1 through 9.");
            }
            for (const requirement of input.value.requirements) {
                if (!requirement.courses.length) throw new Error("Each requirement needs at least one course.");
                requirement.courses = sorted(requirement.courses);
            }
            break;
        case "room_tag": input.value.rooms = sorted(input.value.rooms); break;
        case "slot_tag": input.value.slots = sorted(input.value.slots); break;
        case "conflict_group":
            for (const field of ["courses", "sections", "includes"] as const) input.value[field] = sorted(input.value[field]);
            break;
        case "anti_conflict":
            for (const field of ["courses", "sections"] as const) input.value[field] = sorted(input.value[field]);
            break;
        case "availability": {
            input.value.blocked_slots = sorted(input.value.blocked_slots);
            const windows = input.value.windows.map(({ days, start, end }) => ({ days, start, end })).sort(
                (a, b) => a.days - b.days || a.start - b.start || a.end - b.end);
            input.value.windows = windows.filter((window, i) => i === 0
                || windows[i - 1].days !== window.days || windows[i - 1].start !== window.start || windows[i - 1].end !== window.end);
            break;
        }
        case "preferences":
            input.value.requests = input.value.requests.map((request) => ({
                kind: request.kind, section: request.section, slot: request.slot, other_faculty: request.other_faculty,
                minutes: request.minutes, targets: sorted(request.targets), meetings: [], effective_priority: null,
            }));
            break;
    }
}

export function sameInput(left: InputValue | undefined, right: InputValue | undefined): boolean {
    if (!left || !right) return left === right;
    return left.kind === right.kind && Object.keys(left.value).length === Object.keys(right.value).length
        && Object.entries(left.value).every(([field, value]) =>
            JSON.stringify(value) === JSON.stringify((right.value as Record<string, unknown>)[field]));
}
