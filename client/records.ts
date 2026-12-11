// Internal projections of the typed v1 records decoded in WASM. Fields used
// exclusively by the protocol stay private to the session implementation.
type Named = { name: string };
type Affiliated = Named & { department: string };
type Window = { days: number; start: number; end: number };
type Preference = {
    kind: number; section: string | null; slot: string | null; other_faculty: string | null;
    minutes: number | null; targets: string[]; effective_priority: number | null;
};

export interface Records {
    term: Named & { start_date: string; end_date: string; holidays: string[] };
    department: Named;
    program: Affiliated;
    course: {
        code: string; title: string; department: string; format: string | null;
        prerequisites: string[]; corequisites: string[]; rotations: string[];
        minimum_credits: number | null; maximum_credits: number | null; section_count_override: number | null;
        short_title: string | null; description: string | null; workload_credits: number | null;
        minimum_contact_hours: number | null; maximum_contact_hours: number | null; schedule_type: string | null;
        enrollment_classification: string | null; delivery_method: string | null; required_course: boolean | null;
        rotation_details: string[]; rotation_hiatus: boolean | null;
    };
    section: {
        code: string; course: string; department: string; faculty: string[]; rooms: string[]; slots: string[];
        room_tags: string[]; slot_tags: string[]; primary_section: string | null; supplemental_for: string | null;
        format: string | null; requires_room: boolean; unscheduled: boolean; credit_hours: number | null; campus: string | null;
        workload_credits: number | null; seats_capacity: number | null; waitlist_capacity: number | null;
        room_penalties: { room: string; priority: number }[];
    };
    faculty: Affiliated & {
        employee_number: string | null; phone: string | null;
        minimum_workload_credits: number | null; maximum_workload_credits: number | null;
    };
    availability: { faculty: string; windows: Window[]; blocked_slots: string[] };
    preferences: { faculty: string; days: number; requests: Preference[] };
    room: Named & { building: string; capacity: number };
    slot: Named & { days: number; start: number; duration: number };
    building: Named;
    course_format: Named & {
        default_credits: number | null; default_workload_credits: number | null; weekly_minutes: number | null; workload_multiplier: number | null; meeting_time_multiplier: number | null;
        has_scheduled_meetings: boolean | null;
    };
    room_tag: Named & { rooms: string[] };
    slot_tag: Named & { slots: string[] };
    conflict_group: Affiliated & {
        program: string; priority: number; reduction: number | null; courses: string[]; sections: string[]; includes: string[];
    };
    anti_conflict: { section: string; priority: number; courses: string[]; sections: string[] };
    section_conflict: { first: string; second: string; priority: number };
    assignment: { section: string; slot: string; room: string | null };
    placement: object;
    preference_report: { text: string };
    solve_metadata: { comment: string; optimum_score_prefix: number[] };
    placement_score: { levels: number[]; unplaced: string[] };
    diagnostic: { section: string; faculty: string | null; code: string; detail: string };
}

export type RecordValue = { [K in keyof Records]: { [P in K]: Records[P] } }[keyof Records];
export interface Delta {
    path: string[];
    before: RecordValue | null;
    after: RecordValue | null;
}

export class Dataset {
    private readonly entries = new Map<string, { path: string[]; value: Partial<Records> }>();

    apply(deltas: Delta[]): void {
        for (const { path, after } of deltas) {
            const key = JSON.stringify(path);
            if (after) this.entries.set(key, { path, value: after });
            else this.entries.delete(key);
        }
    }

    values<K extends keyof Records>(kind: K, prepared = false): Records[K][] {
        const result: Records[K][] = [];
        for (const { path, value } of this.entries.values()) {
            if ((path[0] === "prepared") !== prepared) continue;
            const record = value[kind];
            if (record !== undefined) result.push(record);
        }
        return result;
    }
}
