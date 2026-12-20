import type { FacultyWorkload, Lint } from "./lints";
// Internal projections of the typed v1 records decoded in WASM. Fields used
// exclusively by the protocol stay private to the session implementation.
import type { PolicyState, SubmissionEvent } from "./policy";

type Named = { name: string };
type Affiliated = Named & { department: string };
type Window = { days: number; start: number; end: number };
type Preference = {
    kind: number; section: string | null; slot: string | null; other_faculty: string | null;
    minutes: number | null; targets: string[]; meetings?: string[]; effective_priority: number | null;
};

export interface Records {
    footnote: {
        section: string; kind: "cross_listing" | "shared_meeting" | "multiple_meetings" | "participation";
        summary: string; detail: string; related: { kind: "section"; key: string }[];
    };
    workload: FacultyWorkload;
    lint: Lint;
    violation: {priority:number; message:string; meetings:readonly string[]};
    effective_assignment: Records["assignment"];
    effective_preferences: Records["preferences"];
    effective_anti_conflict: Records["anti_conflict"];
    term: Named & { start_date: string; end_date: string; holidays: string[] };
    authorization: PolicyState;
    submission_history: { events: SubmissionEvent[] };
    department: Named;
    program: Affiliated;
    course: {
        code: string; title: string; department: string;
        prerequisites: string[]; corequisites: string[]; rotations: string[];
        minimum_credits: number | null; maximum_credits: number | null; section_count_override: number | null;
        short_title: string | null; description: string | null; workload_credits: number | null;
        minimum_contact_hours: number | null; maximum_contact_hours: number | null; schedule_type: string | null;
        enrollment_classification: string | null; delivery_method: string | null; required_course: boolean | null;
        rotation_details: string[]; rotation_hiatus: boolean | null;
        planned: boolean | null; requested_sections: number | null; faculty_pool: string[];
    };
    prepared_join: {
        id: string; schedule: string; manager: string; members: string[]; meeting_ids: string[];
        contained: string | null; cross_listed: boolean;
    };
    prepared_meeting: {
        contained_by: string | null;
        code: string; department: string; owner: string; rooms: string[]; slots: string[]; faculty: string[];
        requires_room: boolean; preference_faculty: string[]; listings: string[]; credit_hours: number | null;
        room_penalties: { room: string; priority: number }[]; reserves_room: boolean; room_shares: {room: string; other: string}[];
    };
    section: {
        allocations: { faculty: string; credits: number }[];
        code: string; course: string; faculty: string[];
        contact_hours: number | null; schedule_type: string | null; enrollment_classification: string | null; delivery_method: string | null;
        enrollment_term: string | null; historical_enrollment: number | null;
        unscheduled: boolean; credit_hours: number | null; campus: string | null;
        workload_credits: number | null; seats_capacity: number | null; waitlist_capacity: number | null;
    };
    meeting: {
        cross_listed: boolean;
        manager: string | null; join_id: string | null;
        code: string; rooms: string[]; slots: string[]; room_tags: string[]; slot_tags: string[];
        requires_room: boolean; display_only: boolean; contact_hours: number | null; schedule_type: string | null;
        additional_faculty: string[]; reason: string;
        effects: { faculty: string; skip_windows: boolean; skip_occupancy: boolean; skip_preferences: boolean }[];
        overlaps: { faculty: string; other: string; reason: string }[];
        room_exceptions: { room: string; other: string; reason: string; contained: boolean }[];
    };
    section_meeting: {
        contained: boolean;
        meeting_id: string | null;
        rooms: string[]; slots: string[]; room_tags: string[]; slot_tags: string[];
        code: string; meeting: string; attending_faculty: { names: string[] } | null;
        counts_toward_contact: boolean | null; within_section: boolean | null;
        participates_in_curriculum: boolean | null; participates_in_matching: boolean | null; reason: string;
    };
    faculty: Affiliated & {
        employee_number: string | null; phone: string | null;
        first_name: string | null; middle_initial: string | null; last_name: string | null; position: string | null;
        planned: boolean | null;
        releases: { description: string; credits: number }[];
        minimum_workload_credits: number | null; maximum_workload_credits: number | null;
    };
    availability: { faculty: string; windows: Window[]; blocked_slots: string[] };
    preferences: { faculty: string; days: number; requests: Preference[] };
    room: Named & { building: string; capacity: number; departments: string[] };
    slot: Named & { days: number; start: number; duration: number };
    building: Named & { display_name: string | null };
    room_tag: Named & { rooms: string[] };
    slot_tag: Named & { slots: string[] };
    student_group: Affiliated & {
        program: string; priority: number; description: string | null; headcount: number | null; enabled: boolean;
        requirements: { courses: string[] }[];
    };
    conflict_group: Affiliated & {
        description: string | null; program: string; priority: number; reduction: number | null; courses: string[]; sections: string[]; includes: string[];
    };
    anti_conflict: { department: string; program: string; name: string; section: string; priority: number; courses: string[]; sections: string[] };
    section_conflict: { first: string; second: string; priority: number; first_meetings: string[]; second_meetings: string[] };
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

    *keyed<K extends "section_conflict" | "diagnostic" | "anti_conflict">(kind: K, prepared: boolean) {
        for (const {path,value} of this.entries.values()) {
            const row = value[kind];
            if (path[0].startsWith("prepared_") === prepared && row !== undefined) {
                yield {key: JSON.stringify(path[1].split("\0")), value:row};
            }
        }
    }

    values<K extends keyof Records>(kind: K, prepared = false): Records[K][] {
        const result: Records[K][] = [];
        for (const { path, value } of this.entries.values()) {
            if (path[0].startsWith("prepared_") !== prepared) continue;
            const record = value[kind];
            if (record !== undefined) result.push(record);
        }
        return result;
    }
}
