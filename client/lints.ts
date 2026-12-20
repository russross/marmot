import { sectionDetails, memberships } from "./section";
import { Dataset, type Records } from "./records";

export const preferenceNames = [
    "Unknown preference", "Want a day off", "Do not want a day off", "Want the same day off as",
    "Spread classes evenly across days", "Keep back-to-back classes in the same room",
    "Pack classes into as few rooms as possible", "Avoid time slot", "Avoid section in rooms",
    "Avoid section in time slots", "Use the same time pattern", "Avoid gaps shorter than",
    "Avoid gaps longer than", "Avoid class clusters shorter than", "Avoid class clusters longer than",
];

export interface LintRef {
    readonly kind: "meeting" | "section" | "course" | "faculty" | "slot" | "room" | "room_tag" | "slot_tag";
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
const section = (key: string) => ref(/\.\d+$/.test(key) ? "meeting" : "section", key);

export function collectLints(data: Dataset, workloads = facultyWorkloads(data)): Lint[] {
    const findings: Lint[] = [];
    const emit: Emit = (kind: string, priority: number, subject: LintRef, message: string, related: LintRef[] = [], id = "") => {
        findings.push({ key: JSON.stringify([kind, subject.kind, subject.key, id]), kind, priority, subject, message, related });
    }
    checkOfferings(data, emit);
    checkWorkloads(workloads, emit);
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
    const byCourse = new Map<string, Records["section"][]>();
    const excluded = new Set(data.values("faculty").filter(f => f.planned === false).map(f => f.name));
    for (const s of sections) {
        const rows = byCourse.get(s.course) ?? [];
        rows.push(s);
        byCourse.set(s.course, rows);
        for (const name of s.faculty) {
            if (excluded.has(name))
                emit("section.unplanned_faculty", 55, section(s.code), `${name} teaches ${s.code} despite being excluded from the plan.`, [ref("faculty", name)], name);
        }
    }
    for (const course of courses) {
        const rows = byCourse.get(course.code) ?? [];
        const subject = ref("course", course.code);
        const count = rows.length;
        if (course.requested_sections != null && count !== course.requested_sections)
            emit("course.section_count", 50, subject, `${course.code} has ${count} listings against ${course.requested_sections} requested.`, rows.map(s => section(s.code)));
        if (course.planned === false && count)
            emit("course.unplanned", 50, subject, `${course.code} has listings despite being excluded from the plan.`, rows.map(s => section(s.code)));
        if (course.faculty_pool.length) {
            for (const s of rows) {
                const outside = s.faculty.filter(name => !course.faculty_pool.includes(name));
                if (outside.length) emit("section.outside_pool", 45, section(s.code),
                    `${s.code} has instructors outside the planned pool: ${outside.join(", ")}.`, [subject, ...outside.map(name => ref("faculty", name))]);
            }
        }
        if (!count && (course.planned === true || course.rotations.some(r => r.toLowerCase() === season))) {
            emit("course.missing_offering", 50, ref("course", course.code), `${course.code} has no ${season} section.`);
        }
    }
}

export interface FacultyWorkload {
    readonly faculty: string;
    readonly minimum: number | null;
    readonly maximum: number | null;
    readonly teaching: readonly { section: string; credits: number | null }[];
    readonly releases: readonly { description: string; credits: number }[];
    readonly teachingCredits: number;
    readonly releaseCredits: number;
    readonly total: number;
    readonly incomplete: boolean;
}

export function facultyWorkloads(data: Dataset): Map<string, FacultyWorkload> {
    const courses = new Map(data.values("course").map(c => [c.code, c.workload_credits]));
    const shares = new Map<string, { section: string; credits: number | null }[]>();
    for (const s of data.values("section")) {
        const workload = s.workload_credits ?? courses.get(s.course);
        const teachers = new Set(s.faculty);
        for (const name of teachers) {
            const items = shares.get(name) ?? [];
            const allocation = s.allocations.find(a => a.faculty === name);
            items.push({ section: s.code, credits: allocation?.credits ?? (workload == null ? null : workload / teachers.size) });
            shares.set(name, items);
        }
    }
    const round = (n: number) => Number(n.toFixed(8));
    const reports = new Map<string, FacultyWorkload>();
    for (const f of data.values("faculty")) {
        const teaching = shares.get(f.name) ?? [];
        const taught = teaching.reduce((sum, item) => sum + (item.credits ?? 0), 0);
        const released = f.releases.reduce((sum, item) => sum + item.credits, 0);
        reports.set(f.name, {
            faculty: f.name, minimum: f.minimum_workload_credits, maximum: f.maximum_workload_credits,
            teaching, releases: f.releases, teachingCredits: round(taught), releaseCredits: round(released),
            total: round(taught + released), incomplete: teaching.some(item => item.credits === null),
        });
    }
    return reports;
}

function checkWorkloads(reports: ReadonlyMap<string, FacultyWorkload>, emit: Emit) {
    for (const { faculty, minimum, maximum, teaching, total, incomplete } of reports.values()) {
        if (!incomplete && minimum != null && total < minimum)
            emit("faculty.below_minimum", 60, ref("faculty", faculty), `${faculty} has ${total} workload credits, below the minimum of ${minimum}.`, teaching.map(item => section(item.section)));
        if (maximum != null && total > maximum)
            emit("faculty.above_maximum", 65, ref("faculty", faculty), `${faculty} has ${incomplete ? "at least " : ""}${total} workload credits, above the maximum of ${maximum}.`, teaching.map(item => section(item.section)));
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
    const domains = new Map(data.values("prepared_meeting", true).map(s => [s.code, s]));
    const effective = new Map(data.values("preferences", true).map(p => [p.faculty, p.requests]));
    const roomTags = new Map(data.values("room_tag").map(t => [t.name, t.rooms]));
    const slotTags = new Map(data.values("slot_tag").map(t => [t.name, t.slots]));
    const deferred = new Set(data.values("diagnostic").filter(d => d.code === "preference_balancing_deferred").map(d => d.faculty));
    const penalized = new Map<string, Set<string>>();
    function penalize(code: string, names: string[]) {
        const set = penalized.get(code) ?? new Set<string>();
        for (const name of names) set.add(name);
        penalized.set(code, set);
    }
    for (const p of data.values("preferences")) {
        p.requests.forEach((r, i) => {
            const prepared = effective.get(p.faculty)?.[i];
            const active = prepared?.effective_priority != null;
            if (r.kind === 7 && active && r.slot) {
                for (const d of domains.values()) if (d.preference_faculty.includes(p.faculty)) penalize(d.code, [r.slot]);
            }
            let unmatched = false;
            if (r.section && (r.kind === 8 || r.kind === 9)) {
                const selector = r.section.replace(/\.1$/, "");
                const code = selector;
                const selected = prepared?.meetings ?? [code];
                const rooms = r.kind === 8;
                for (const tag of r.targets) {
                    const members = (rooms ? roomTags : slotTags).get(tag) ?? [];
                    const matches = selected.filter(name => {
                        const d = domains.get(name);
                        return members.some(m => (rooms ? d?.rooms : d?.slots)?.includes(m));
                    });
                    if (!matches.length) {
                        unmatched = true;
                        emit("preference.unmatched_target", 30, section(code),
                            `${p.faculty}'s preference for ${r.section} matches no eligible ${rooms ? "room" : "time"} in ${tag}.`,
                            [ref("faculty", p.faculty), ref(rooms ? "room_tag" : "slot_tag", tag)], JSON.stringify([p.faculty, i, tag]));
                    } else if (!rooms && active) for (const name of matches) penalize(name, members);
                }
            }
            if (prepared && !active && !unmatched && !deferred.has(p.faculty)) {
                const label = [preferenceNames[r.kind], r.slot, r.section, r.other_faculty,
                    r.minutes == null ? null : `${r.minutes} min`].filter(Boolean).join(" ");
                emit("preference.inactive", 20, ref("faculty", p.faculty),
                    `${p.faculty}’s request ${i + 1} (${label}) has no effective priority and does not affect scheduling.`,
                    r.section ? [section(r.section)] : [], String(i));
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
    const domains = new Map(data.values("prepared_meeting", true).map(s => [s.code, s]));
    const slots = new Map(data.values("slot").map(s => [s.name, s]));
    const tagSlots = new Map(data.values("slot_tag").map(t => [t.name, new Set(t.slots)]));
    const links = memberships(data.values("section_meeting"));
    const meetings = new Map(data.values("meeting").map(m => [m.code,m]));
    for (const s of meetings.values()) {
        for (const e of s.overlaps) emit("section.faculty_overlap", 50, section(s.code),
            e.faculty + " may overlap " + s.code + " with " + e.other + ". " + e.reason,
            [ref("faculty", e.faculty), section(e.other)], JSON.stringify([e.faculty, e.other]));
    }
    const unplaced = new Set(data.values("placement_score", true)[0]?.unplaced);
    const raw = new Map(sections.map(s => [s.code,s]));
    const capacity = new Map(data.values("room").map(r => [r.name, r.capacity]));
    for (const domain of domains.values()) {
        const checkCapacity = (room: string, listings: string[], other?: string) => {
            const members = [...new Set(listings)];
            if (members.length < 2) return;
            const seats = members.reduce((n, code) => n + (raw.get(code)?.seats_capacity ?? 0), 0);
            const limit = capacity.get(room);
            if (limit != null && seats > limit) emit("section.shared_capacity", 65, section(domain.code),
                `${members.join(", ")} total ${seats} seats. ${room} has ${limit}.`,
                [ref("room", room), ...members.map(section)], other ? room + "/" + other : room);
        };
        for (const room of domain.rooms) checkCapacity(room, domain.listings);
        for (const share of domain.room_shares) {
            const other = domains.get(share.other);
            if (other && other.code > domain.code) {
                checkCapacity(share.room, [...domain.listings, ...other.listings], other.code);
            }
        }
    }
    for (const s of sections) {
        const c = courses.get(s.course);
        const d = sectionDetails(s, c);
        {
            const review = (field: string, value: number | string | null, baseline: number | string | null | undefined, upper = baseline) => {
                const choice = baseline !== upper || baseline === "in_person_and_online";
                if (value == null) {
                    if (choice || baseline == null)
                        emit("section.unknown_" + field, field === "workload" ? 70 : 55, section(s.code), `${s.code} needs a value for ${field}.`);
                    return;
                }
                if (!choice && value === baseline) return;
                const outside = typeof value === "number"
                    ? (typeof baseline === "number" && value < baseline) || (typeof upper === "number" && value > upper)
                    : baseline != null && !(choice && ["in_person", "online"].includes(value));
                const source = baseline === upper ? baseline ?? "missing" : `${baseline ?? "?"}–${upper ?? "?"}`;
                emit(outside ? "section.override" : "section.clarification", outside ? 50 : 5, section(s.code),
                    `${s.code} sets ${field} to ${value} (course ${source}).`, [ref("course", s.course)], field);
            };
            review("credits", s.credit_hours, c?.minimum_credits, c?.maximum_credits);
            if (s.workload_credits !== null || s.allocations.length) {
                const workload = s.workload_credits ?? c?.workload_credits;
                const share = workload == null || !s.faculty.length ? null : workload / s.faculty.length;
                const overrides = new Map(s.allocations.map(a => [a.faculty, a.credits]));
                const credits = s.faculty.map(name => overrides.get(name) ?? share);
                const total = credits.includes(null) ? "unknown" : credits.reduce<number>((sum, n) => sum + (n ?? 0), 0);
                const detail = s.faculty.map((name, i) => `${name} ${credits[i] ?? "unknown"} (${overrides.has(name) ? "override" : "default"})`).join(", ");
                emit("section.workload_override", 5, section(s.code),
                    `${s.code} workload: course ${c?.workload_credits ?? "unknown"}, section ${workload ?? "unknown"}, equal share ${share ?? "unknown"}. ${detail}. Total ${total}.`,
                    s.faculty.map(name => ref("faculty", name)));
            }
            review("workload", s.workload_credits, c?.workload_credits);
            review("contact_hours", s.contact_hours, c?.minimum_contact_hours, c?.maximum_contact_hours);
            review("schedule_type", s.schedule_type, c?.schedule_type);
            review("enrollment_classification", s.enrollment_classification, c?.enrollment_classification);
            review("delivery_method", s.delivery_method, c?.delivery_method);
        }
        const group = links.get(s.code) ?? [];
        const owners = group.map(link => link.contained ? link.code : link.meeting);
        if (group.length > 1 && owners.some(k => unplaced.has(k))) {
            const missing = owners.filter(k => unplaced.has(k));
            emit("section.incomplete", 80, section(s.code), s.code + " needs placement of " + missing.join(", ") + ".", missing.map(section));
        }
        const counted = group.filter(link => link.counts_toward_contact !== false);
        if (counted.length) checkMinutes(s.code, counted, d.minutes);
        for (const link of group) {
            const meeting = meetings.get(link.code);
            if (!meeting) continue;
            const component = meeting.contact_hours != null || meeting.schedule_type != null;
            const details = sectionDetails(s,c,meeting);
            if (component) checkMinutes(meeting.code,[link],details.minutes);
            if (!component && (counted.length !== 1 || counted[0] !== link)) continue;
            const preferred = Object.values(details.tags).flat();
            if (!preferred.length) continue;
            const selected = new Set(meeting.slots);
            for (const tag of meeting.slot_tags) for (const name of tagSlots.get(tag) ?? []) selected.add(name);
            const names = [...selected];
            const covering = preferred.filter(tag => tagSlots.has(tag) && names.every(name => tagSlots.get(tag)?.has(name)));
            const wider = covering.find(tag => tagSlots.get(tag)!.size > selected.size);
            if (names.length && wider) {
                emit("section.narrow_slot_tag", 30, section(meeting.code),
                    `${meeting.code} selects ${names.length} time slot${names.length === 1 ? "" : "s"}. ${wider} covers the selection and offers ${tagSlots.get(wider)!.size} before faculty availability.`,
                    [ref("slot_tag", wider)]);
            } else if (names.length && !covering.length && names.every(name => preferred.some(tag => tagSlots.get(tag)?.has(name)))) {
                emit("section.mixed_slot_patterns", 35, section(meeting.code),
                    `${meeting.code} combines times from different bell patterns. Check the time band and lab starts.`, names.map(name => ref("slot", name)));
            } else if (names.length && (meeting.slots.length || meeting.slot_tags.length !== 1 || !preferred.includes(meeting.slot_tags[0]))) {
                emit("section.nonstandard_slot_tag", 30, section(meeting.code), covering.length
                    ? `${meeting.code} can express the same times with ${covering[0]}.`
                    : `${meeting.code} uses times outside the standard patterns. Check the exception.`);
            }
        }
    }

    function checkMinutes(code: string, counted: Records["section_meeting"][], expected: number | null) {
        // Accumulate distinct weekly totals without enumerating slot combinations.
        let groups = new Map<number, LintRef[]>([[0, []]]);
        for (const member of counted) {
            const options = new Map<number, LintRef[]>();
            for (const name of domains.get(member.contained ? member.code : member.meeting)?.slots ?? []) {
                const slot = slots.get(name);
                if (!slot) continue;
                const minutes = slot.duration * slot.days.toString(2).replaceAll("0", "").length;
                const refs = options.get(minutes) ?? [];
                refs.push(ref("slot", name));
                options.set(minutes, refs);
            }
            const sums = new Map<number, LintRef[]>();
            for (const [total, previous] of groups) for (const [minutes, refs] of options) {
                sums.set(total + minutes, [...previous, ...refs]);
            }
            groups = sums;
        }
        if (groups.size > 1) {
            const values = [...groups.keys()].sort((a,b) => a-b).join(", ");
            emit("section.mixed_contact_times", 40, section(code),
                `${code} mixes eligible times providing ${values} minutes per week.`, [...groups.values()].flat());
        }
        if (expected == null) return;
        const mismatch = [...groups].filter(([minutes]) => Math.abs(minutes - expected) > 0.000001);
        if (mismatch.length) {
            const values = mismatch.map(([minutes]) => minutes).sort((a,b) => a-b).join(", ");
            emit("section.contact_time", 40, section(code),
                `${code} has eligible slots providing ${values} minutes per week, expected ${expected}.`,
                mismatch.flatMap(([, refs]) => refs));
        }
    }
}

