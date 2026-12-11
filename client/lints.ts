import { Dataset } from "./records";

export interface LintRef {
    readonly kind: "section" | "course" | "faculty" | "slot" | "room" | "room_tag" | "slot_tag";
    readonly key: string;
}

export interface Lint {
    readonly key: string;
    readonly kind: string;
    readonly priority: number;
    readonly message: string;
    readonly subject: LintRef;
    readonly related: readonly LintRef[];
}

const ref = (kind: LintRef["kind"], key: string): LintRef => ({ kind, key });
const section = (key: string) => ref("section", key);

export function collectLints(data: Dataset): Lint[] {
    const findings: Lint[] = [];
    const emit: Emit = (kind: string, priority: number, subject: LintRef, message: string, related: LintRef[] = [], id = "") => {
        findings.push({ key: JSON.stringify([kind, subject.kind, subject.key, id]), kind, priority, subject, message, related });
    }
    checkOfferings(data, emit);
    checkWorkloads(data, emit);
    checkDomains(data, emit);
    checkPreferences(data, emit);
    checkContactTime(data, emit);
    return findings.sort((a,b) => b.priority - a.priority || a.key.localeCompare(b.key));
}

type Emit = (kind: string, priority: number, subject: LintRef, message: string, related?: LintRef[], id?: string) => void;

function checkOfferings(data: Dataset, emit: Emit) {
    const sections = data.values("section");
    const courses = data.values("course");
    const season = data.values("term")[0]?.name.split(" ")[0].toLowerCase();
    const offered = new Set(sections.filter(s => !s.supplemental_for).map(s => s.course));
    for (const course of courses) {
        if (!offered.has(course.code) && course.rotations.some(r => r.toLowerCase() === season)) {
            emit("course.missing_offering", 50, ref("course", course.code), `${course.code} has no ${season} section.`);
        }
    }
}

function checkWorkloads(data: Dataset, emit: Emit) {
    const sections = data.values("section");
    const loads = new Map<string, { known: number; incomplete: boolean; sections: LintRef[] }>();
    for (const s of sections) {
        if (s.primary_section || s.supplemental_for) continue;
        if (s.workload_credits == null) emit("section.unknown_workload", 70, section(s.code), `${s.code} has no workload credits entered.`);
        const teachers = new Set(s.faculty);
        for (const name of teachers) {
            const load = loads.get(name) ?? { known: 0, incomplete: false, sections: [] };
            load.sections.push(section(s.code));
            load.incomplete ||= s.workload_credits == null;
            load.known += (s.workload_credits ?? 0) / teachers.size;
            loads.set(name, load);
        }
    }
    for (const f of data.values("faculty")) {
        const load = loads.get(f.name) ?? { known: 0, incomplete: false, sections: [] };
        const total = Number(load.known.toFixed(8));
        if (!load.incomplete && f.minimum_workload_credits != null && total < f.minimum_workload_credits)
            emit("faculty.below_minimum", 60, ref("faculty", f.name), `${f.name} has ${total} workload credits, below the minimum of ${f.minimum_workload_credits}.`, load.sections);
        if (f.maximum_workload_credits != null && total > f.maximum_workload_credits)
            emit("faculty.above_maximum", 65, ref("faculty", f.name), `${f.name} has ${load.incomplete ? "at least " : ""}${total} workload credits, above the maximum of ${f.maximum_workload_credits}.`, load.sections);
    }
}

function checkDomains(data: Dataset, emit: Emit) {
    for (const d of data.values("diagnostic")) {
        if (d.code === "empty_room_domain" || d.code === "empty_time_domain")
            emit("section." + d.code, 90, section(d.section), d.detail);
    }
}

function checkPreferences(data: Dataset, emit: Emit) {
    const sections = data.values("section");
    const raw = new Map(sections.map(s => [s.code, s]));
    const domains = new Map(data.values("section", true).map(s => [s.code, s]));
    const effective = new Map(data.values("preferences", true).map(p => [p.faculty, p.requests]));
    const roomTags = new Map(data.values("room_tag").map(t => [t.name, t.rooms]));
    const slotTags = new Map(data.values("slot_tag").map(t => [t.name, t.slots]));
    const penalized = new Map<string, Set<string>>();
    function penalize(code: string, names: string[]) {
        const set = penalized.get(code) ?? new Set<string>();
        for (const name of names) set.add(name);
        penalized.set(code, set);
    }
    for (const p of data.values("preferences")) {
        p.requests.forEach((r, i) => {
            const active = effective.get(p.faculty)?.[i]?.effective_priority != null;
            if (r.kind === 7 && active && r.slot) {
                for (const d of domains.values()) if (d.faculty.includes(p.faculty)) penalize(d.code, [r.slot]);
            }
            if (!r.section || (r.kind !== 8 && r.kind !== 9)) return;
            const code = raw.get(r.section)?.primary_section ?? r.section;
            const d = domains.get(code);
            const rooms = r.kind === 8;
            for (const tag of r.targets) {
                const members = (rooms ? roomTags : slotTags).get(tag) ?? [];
                const matches = members.filter(m => (rooms ? d?.rooms : d?.slots)?.includes(m));
                if (!matches.length) emit("preference.unmatched_target", 30, section(code),
                    `${p.faculty}'s preference for ${r.section} matches no eligible ${rooms ? "room" : "time"} in ${tag}.`,
                    [ref("faculty", p.faculty), ref(rooms ? "room_tag" : "slot_tag", tag)], JSON.stringify([p.faculty, i, tag]));
                else if (!rooms && active) penalize(code, matches);
            }
        });
    }
    for (const d of domains.values()) {
        const subject = section(d.code);
        if (d.slots.length && d.slots.every(k => penalized.get(d.code)?.has(k)))
            emit("section.all_times_penalized", 45, subject, `Every eligible time for ${d.code} has a penalty.`);
        const penalizedRooms = new Set(d.room_penalties.map(p => p.room));
        if (d.rooms.length && d.rooms.every(k => penalizedRooms.has(k)))
            emit("section.all_rooms_penalized", 45, subject, `Every eligible room for ${d.code} has a penalty.`);
    }
}

function checkContactTime(data: Dataset, emit: Emit) {
    const sections = data.values("section");
    const courses = new Map(data.values("course").map(c => [c.code, c]));
    const formats = new Map(data.values("course_format").map(f => [f.name, f]));
    const domains = new Map(data.values("section", true).map(s => [s.code, s]));
    const slots = new Map(data.values("slot").map(s => [s.name, s]));
    for (const s of sections) {
        if (s.primary_section) continue;
        const course = courses.get(s.course);
        const format = formats.get(s.format ?? course?.format ?? "");
        const credits = s.credit_hours ?? (course?.minimum_credits === course?.maximum_credits ? course?.minimum_credits : null);
        if (credits == null && !s.supplemental_for)
            emit("section.unknown_credits", 55, section(s.code), `${s.code} needs section credits or a fixed catalog credit value.`);
        if (!format && !s.supplemental_for && domains.get(s.code)?.slots.length)
            emit("section.unknown_format", 25, section(s.code), `${s.code} has scheduled time options but no course or section format.`);
        const base = s.supplemental_for ? 50 : format?.weekly_minutes ??
            (credits != null && format?.meeting_time_multiplier != null ? credits * 50 * format.meeting_time_multiplier : null);
        const expected = base == null ? null : base * (/-\d+[AB]$/.test(s.supplemental_for ?? s.code) ? 2 : 1);
        const groups = new Map<number, LintRef[]>();
        for (const name of domains.get(s.code)?.slots ?? []) {
            const slot = slots.get(name);
            if (!slot) continue;
            const minutes = slot.duration * slot.days.toString(2).replaceAll("0", "").length;
            const group = groups.get(minutes) ?? [];
            group.push(ref("slot", name));
            groups.set(minutes, group);
        }
        const mismatch = [...groups].filter(([minutes]) => expected == null || Math.abs(minutes - expected) > 0.000001);
        if (expected != null ? mismatch.length : groups.size > 1) {
            const values = mismatch.map(([minutes]) => minutes).sort((a,b) => a-b).join(", ");
            emit(expected == null ? "section.mixed_contact_times" : "section.contact_time", 40, section(s.code),
                `${s.code} has eligible slots providing ${values} minutes per week${expected == null ? "" : `; expected ${expected}`}.`,
                mismatch.flatMap(([, refs]) => refs));
        }
    }
}

