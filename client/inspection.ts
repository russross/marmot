import { refOf, type InputKind, type InputRef } from "./inputs";
import { meetingOwner, memberships, sectionDetails } from "./section";
import { collectLints, facultyWorkloads, type FacultyWorkload, preferenceNames, type Lint } from "./lints";
import { Dataset, type Records } from "./records";

export const kinds = [
    "term", "departments", "programs", "courses", "sections", "meetings", "faculty", "rooms", "timeslots",
    "buildings", "roomtags", "slottags", "conflicts", "studentgroups", "anticonflicts",
    "sectionconflicts", "placements", "diagnostics",
] as const;

export type Kind = typeof kinds[number];
export type Scope =
    | { readonly level: "college" }
    | { readonly level: "department"; readonly department: string }
    | { readonly level: "program"; readonly department: string; readonly program: string }
    | { readonly level: "faculty"; readonly faculty: string };

export interface Item {
    readonly key: string;
    readonly summary: string;
}
export interface Detail {
    readonly label: string;
    readonly values: readonly string[];
}
export interface Inspection extends Item {
    readonly details: readonly Detail[];
    readonly related: readonly { readonly label: string; readonly items: readonly Item[] }[];
}
export interface Query {
    readonly kind: Kind;
    readonly terms?: readonly string[];
}

export interface InputRow<K extends InputKind> {
    readonly ref: InputRef<K>;
    readonly value: Records[K];
}

export interface TimetableSection {
    readonly section: Records["section"];
    readonly title: string;
    readonly instructors: readonly string[];
    readonly details: ReturnType<typeof sectionDetails>;
    readonly memberships: readonly Records["section_meeting"][];
}

export interface TimetableMeeting {
    readonly meeting: Records["meeting"];
    readonly domain: Records["prepared_meeting"];
    readonly block: "A" | "B" | "full";
    readonly stored: Records["assignment"] | null;
    readonly placement: { slot: Records["slot"]; room: Records["room"] | null } | null;
}

export interface Timetable {
    readonly placement: "absent" | "active";
    readonly sections: readonly TimetableSection[];
    readonly meetings: readonly TimetableMeeting[];
}

interface Row extends Item {
    readonly kind: Kind;
    readonly details: Detail[];
    readonly links: Map<string, Set<string>>;
}

const order = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);
const byKey = (a: Item, b: Item) => order(a.key, b.key);
const key = (kind: Kind, ...parts: string[]) => JSON.stringify([kind, ...parts]);
const days = (value: number) => [..."MTWRFSU"].filter((_, index) => value & (1 << index)).join("");
const clock = (value: number) => `${Math.floor(value / 60).toString().padStart(2, "0")}:${(value % 60).toString().padStart(2, "0")}`;
const detail = (label: string, ...values: (string | number | boolean | null | undefined)[]): Detail => ({
    label, values: values.filter((value) => value != null && value !== "").map(String),
});
const priority = (level: number) => level === 0 ? "hard" : `priority ${level}`;
export class InspectionIndex {
    private readonly rows = new Map<string, Row>();
    private readonly owned = new Map<string, Set<string>>();
    private readonly departments: Records["department"][];
    private readonly programs: Records["program"][];
    private readonly faculty: Records["faculty"][];

    private readonly reports: Map<string, FacultyWorkload>;
    private readonly findings: Lint[];

    private readonly timetableSections: TimetableSection[] = [];
    private readonly timetableMeetings: TimetableMeeting[] = [];
    private readonly placed: boolean;

    constructor(private readonly data: Dataset) {
        this.reports = facultyWorkloads(data);
        this.findings = collectLints(data, this.reports);
        this.departments = data.values("department");
        this.programs = data.values("program");
        this.faculty = data.values("faculty");

        // Register each canonical row first. Links reference stable natural
        // identities and are resolved only when a view is read.
        const term = data.values("term")[0];
        const score = data.values("placement_score", true)[0];
        const solve = data.values("solve_metadata", true)[0];
        const placed = data.values("placement").length > 0;
        this.placed = placed;
        if (term) {
            this.add("term", [term.name], term.name, [
                detail("Dates", term.start_date, term.end_date), detail("Holidays", ...term.holidays),
                detail("Placement", placed ? "Active placement" : "No placement yet"),
                detail("Placement comment", solve?.comment),
                detail("Certified score prefix", solve?.optimum_score_prefix.length ? solve.optimum_score_prefix.join(", ") : undefined),
                detail("Score", ...(score?.levels.flatMap((count, level) => count ? [`${level}: ${count}`] : []) ?? [])),
                detail("Unplaced count", score?.unplaced.length),
            ]);
        }
        for (const item of this.departments) this.add("departments", [item.name], item.name);
        for (const item of this.programs) {
            const row = this.add("programs", [item.department, item.name], `${item.name} (${item.department})`);
            this.link(row, "Department", key("departments", item.department));
            this.own(key("departments", item.department), row);
        }
        for (const item of data.values("building")) this.add("buildings", [item.name], item.name, [detail("Display name", item.display_name)]);

        const rooms = new Map(data.values("room").map(item => [item.name, item]));
        const slots = new Map(data.values("slot").map(item => [item.name, item]));
        for (const item of rooms.values()) {
            const row = this.add("rooms", [item.name], `${item.name} · ${item.capacity} seats`, [detail("Room allocation", ...item.departments.length ? item.departments : ["All departments"])]);
            this.link(row, "Building", key("buildings", item.building));
            this.link(key("buildings", item.building), "Rooms", row);
        }
        for (const item of slots.values()) {
            this.add("timeslots", [item.name], `${item.name} · ${days(item.days)} ${clock(item.start)}–${clock(item.start + item.duration)}`);
        }
        for (const item of data.values("room_tag")) {
            const row = this.add("roomtags", [item.name], item.name);
            this.link(row, "Member rooms", ...item.rooms.map((name) => key("rooms", name)));
            for (const name of item.rooms) this.link(key("rooms", name), "Room tags", row);
        }
        for (const item of data.values("slot_tag")) {
            const row = this.add("slottags", [item.name], item.name);
            this.link(row, "Member times", ...item.slots.map((name) => key("timeslots", name)));
            for (const name of item.slots) this.link(key("timeslots", name), "Time tags", row);
        }

        const courses = data.values("course");
        const catalog = new Map(courses.map(c => [c.code, c]));
        for (const item of courses) {
            const row = this.add("courses", [item.code], `${item.code} · ${item.title} (${item.department})`, [
                detail("Credits, minimum and maximum", item.minimum_credits, item.maximum_credits),
                detail("Short title", item.short_title), detail("Description", item.description),
                detail("Planned", item.planned), detail("Requested sections", item.requested_sections),
                detail("Faculty pool", ...item.faculty_pool),
                detail("Workload credits", item.workload_credits), detail("Contact hours, minimum and maximum", item.minimum_contact_hours, item.maximum_contact_hours),
                detail("Schedule type", item.schedule_type), detail("Enrollment classification", item.enrollment_classification),
                detail("Delivery method", item.delivery_method), detail("Required course", item.required_course),
                detail("Section count override", item.section_count_override), detail("Rotations", ...item.rotations),
                detail("Rotation details", ...item.rotation_details), detail("Rotation hiatus", item.rotation_hiatus),
            ]);
            this.link(row, "Prerequisites", ...item.prerequisites.map((id) => key("courses", id)));
            this.link(row, "Corequisites", ...item.corequisites.map((id) => key("courses", id)));
            this.own(key("departments", item.department), row);
        }

        const availability = new Map(data.values("availability").map((item) => [item.faculty, item]));
        const requests = new Map(data.values("preferences").map((item) => [item.faculty, item]));
        const effective = new Map(data.values("preferences", true).map((item) => [item.faculty, item]));
        for (const item of this.faculty) {
            const list = requests.get(item.name);
            const prepared = effective.get(item.name);
            const report = this.reports.get(item.name)!;
            const row = this.add("faculty", [item.name], `${item.name} (${item.department})`, [
                detail("Employee number", item.employee_number), detail("Phone", item.phone),
                detail("Position", item.position), detail("Planned", item.planned),
                detail("First name", item.first_name), detail("Middle initial", item.middle_initial), detail("Last name", item.last_name),
                detail("Minimum workload", report.minimum), detail("Maximum workload", report.maximum),
                detail("Teaching credits", ...report.teaching.map(t => t.section + ": " + (t.credits ?? "unknown"))),
                detail("Releases", ...report.releases.map(r => r.description + ": " + r.credits)),
                detail("Total workload", (report.incomplete ? "At least " : "") + report.total),
                detail("Availability", ...(availability.get(item.name)?.windows.map((window) =>
                    `${days(window.days)} ${clock(window.start)}–${clock(window.end)}`) ?? [])),
                detail("Blocked time slots", ...(availability.get(item.name)?.blocked_slots ?? [])),
                detail("Preference days", list ? days(list.days) : undefined),
                detail("Preferences", ...(list?.requests.map((request, index) => {
                    const level = prepared?.requests[index]?.effective_priority;
                    return [`${index + 1}. ${preferenceNames[request.kind] ?? "Unknown preference"}`,
                        request.section, request.slot, request.other_faculty,
                        request.minutes === null ? null : `${request.minutes} min`, request.targets.join(", "),
                        level == null ? "(inactive)" : `(effective priority ${level})`].filter(Boolean).join(" ");
                }) ?? [])),
            ]);
            this.own(key("departments", item.department), row);
        }

        const sections = data.values("section");
        const raw = new Map(sections.map((item) => [item.code, item]));
        const prepared = new Map(data.values("prepared_meeting", true).map((item) => [item.code, item]));
        const unplaced = new Set(score?.unplaced);
        const assignments = new Map(data.values("assignment").map((item) => [item.section, item]));
        const links = memberships(data.values("section_meeting"));
        const physical = new Map(data.values("meeting").map(m => [m.code,m]));
        const state = (code: string) => {
            const assignment = assignments.get(code);
            return unplaced.has(code) ? "Unplaced" : assignment ? assignment.slot + (assignment.room ? " in " + assignment.room : "")
                : placed ? "Unplaced" : "No placement yet";
        };
        for (const item of sections) {
            const effective = sectionDetails(item, catalog.get(item.course));
            const listing = item.code;
            const members = links.get(listing) ?? [];
            const instructors = raw.get(listing)?.faculty ?? [];
            this.timetableSections.push({
                section: item, title: catalog.get(item.course)?.title ?? "", instructors, details: effective, memberships: members,
            });
            const times = members.map(link => state(link.meeting)).join(", ") || "Unscheduled";
            const row = this.add("sections", [item.code], item.code + " (" + (catalog.get(item.course)?.department ?? "") + ") · " + times, [
                detail("Credits", effective.credits), detail("Workload credits", effective.workload),
                detail("Contact hours", effective.hours), detail("Schedule type", effective.schedule),
                detail("Enrollment classification", effective.classification), detail("Delivery method", effective.delivery),
                detail("Seats", item.seats_capacity), detail("Waitlist capacity", item.waitlist_capacity),
                detail("Campus", item.campus), detail("Historical enrollment", item.enrollment_term, item.historical_enrollment),
                ...members.flatMap(link => [
                    detail(link.code, link.meeting, link.reason),
                    detail("Faculty contribution " + link.code, link.attending_faculty?.names.join(", ") ?? "Inherited"),
                    detail("Counts toward contact " + link.code, link.counts_toward_contact ?? true),
                    detail("Required within section " + link.code, link.within_section ?? true),
                    detail("Curriculum participation " + link.code, link.participates_in_curriculum ?? true),
                    detail("Exact matching " + link.code, link.participates_in_matching ?? true),
                ]),
            ]);
            this.own(key("departments", (catalog.get(item.course)?.department ?? "")), row);
            const course = key("courses", item.course);
            this.link(course, "Sections", row);
            this.link(row, "Course", course);
            for (const name of instructors) {
                const teacher = key("faculty", name);
                this.link(row, "Faculty", teacher);
                this.link(teacher, "Sections", row);
                this.own(teacher, row);
            }
            for (const link of members) {
                const m = key("meetings",link.meeting);
                this.link(row, "Meetings", m);
                this.link(row, "Placement", key("placements",link.meeting));

            }
        }
        for (const [code, item] of physical) {
            const domain = prepared.get(code);
            if (!domain) continue;
            const assignment = assignments.get(code);
            const slot = assignment && !unplaced.has(code) ? slots.get(assignment.slot) : undefined;
            const room = assignment?.room ? rooms.get(assignment.room) : null;
            const suffix = /-\d+([AB])$/.exec(domain.owner)?.[1];
            this.timetableMeetings.push({
                meeting: item, domain, block: suffix === "A" || suffix === "B" ? suffix : "full",
                stored: assignment ?? null, placement: placed && slot && room !== undefined ? { slot, room } : null,
            });
            const row = this.add("meetings", [code], code + " · " + state(code), [
                detail("Owner",domain.owner), detail("Participating listings",...domain.listings),
                detail("Attending faculty", ...(domain.faculty.length ? domain.faculty : ["None"])),
                detail("Ignored for preferences", ...domain.faculty.filter(f => !domain.preference_faculty.includes(f))),
                detail("Requires room",domain.requires_room), detail("Reserves room",domain.reserves_room),
                detail("Reason",item.reason), detail("Component hours",item.contact_hours), detail("Schedule type",item.schedule_type),
                detail("Room sharing",...domain.room_shares.map(e => e.room + " with " + e.other)),
                ...item.room_exceptions.map(e => detail(e.contained ? "Contained in" : "Room exception", e.other,e.reason)),
                ...item.effects.map(e => detail(e.faculty, e.skip_windows ? "Skip availability windows" : null,
                    e.skip_occupancy ? "No reservation" : null, e.skip_preferences ? "Skip preferences" : null)),
                ...item.overlaps.map(e => detail("Faculty overlap", e.faculty,e.other,e.reason)),
                detail("Penalized rooms", ...domain.room_penalties.map(p => p.room + " (" + priority(p.priority) + ")")),
            ]);
            this.link(row,"Sections",...domain.listings.map(id => key("sections",id)));
            for (const name of domain.faculty) {
                const teacher = key("faculty", name);
                this.link(row,"Faculty",teacher);
                this.link(teacher,"Meetings",row);
                this.own(teacher,row);
                for (const listing of domain.listings) this.own(teacher,key("sections",listing));
            }
            this.link(row, "Explicit rooms", ...item.rooms.map(id => key("rooms", id)));
            this.link(row, "Explicit times", ...item.slots.map(id => key("timeslots", id)));
            this.link(row, "Room tags", ...item.room_tags.map(id => key("roomtags", id)));
            this.link(row, "Time tags", ...item.slot_tags.map(id => key("slottags", id)));
            this.link(row, "Eligible rooms", ...domain.rooms.map(id => key("rooms", id)));
            this.link(row, "Eligible times", ...domain.slots.map(id => key("timeslots", id)));
            for (const name of domain.rooms) this.link(key("rooms", name), "Eligible meetings", row);
            for (const name of domain.slots) this.link(key("timeslots", name), "Eligible meetings", row);
            for (const name of item.room_tags) this.link(key("roomtags", name), "Meetings using tag", row);
            for (const name of item.slot_tags) this.link(key("slottags", name), "Meetings using tag", row);
            if (assignment || placed) {
                const placement = this.add("placements", [code], code + " · " + state(code),
                    unplaced.has(code) && assignment ? [detail("Stored assignment", assignment.slot, assignment.room)] : []);
                this.link(row,"Placement",placement);
                this.link(placement,"Meeting",row);
                this.link(placement,"Sections",...domain.listings.map(id => key("sections",id)));
                if (assignment && !unplaced.has(code)) {
                    this.link(placement,"Time",key("timeslots",assignment.slot));
                    this.link(key("timeslots",assignment.slot),"Placed meetings",row);
                    if (assignment.room) {
                        this.link(placement,"Room",key("rooms",assignment.room));
                        this.link(key("rooms",assignment.room),domain.reserves_room ? "Reserved by" : "Reported by",row);
                    }
                }
            }
        }

        for (const item of data.values("student_group")) {
            const program = key("programs", item.department, item.program);
            const row = this.add("studentgroups", [item.department, item.program, item.name],
                `${item.name} · ${item.program} (${item.department}) · ${priority(item.priority)}`, [
                    detail("Description", item.description), detail("Headcount", item.headcount), detail("Enabled", item.enabled),
                    detail("Requirements", ...item.requirements.map(r => r.courses.join(" OR "))),
                ]);
            this.own(program, row);
            this.own(key("departments", item.department), row);
            this.link(program, "Student groups", row);
            this.link(row, "Program", program);
            for (const code of item.requirements.flatMap(r => r.courses)) {
                const course = key("courses", code);
                this.link(row, "Named courses", course);
                this.link(course, "Programs", program);
                this.link(course, "Student groups", row);
                this.own(program, course);
                for (const section of sections.filter(s => s.course === code)) this.own(program, key("sections", section.code));
            }
        }
        for (const item of data.values("conflict_group")) {
            const program = key("programs", item.department, item.program);
            const row = this.add("conflicts", [item.department, item.program, item.name],
                `${item.name} · ${item.program} (${item.department}) · ${priority(item.priority)}`, [
                    detail("Description", item.description), detail("Reduction", item.reduction),
                ]);
            this.own(program, row);
            this.own(key("departments", item.department), row);
            this.link(program, "Conflict sets", row);
            this.link(row, "Program", program);
            this.link(row, "Includes", ...item.includes.map((name) => key("conflicts", item.department, item.program, name)));
            for (const code of item.courses) {
                const course = key("courses", code);
                this.link(row, "Named courses", course);
                this.link(course, "Programs", program);
                this.link(course, "Conflict sets", row);
                this.own(program, course);
                for (const section of sections.filter((section) => section.course === code)) {
                    this.own(program, key("sections", section.code));
                }
            }
            for (const code of item.sections) {
                const section = key("sections", code);
                const courseCode = raw.get(code)?.course;
                this.link(row, "Named sections", section);
                this.link(section, "Conflict sets", row);
                this.own(program, section);
                if (courseCode) {
                    const course = key("courses", courseCode);
                    this.own(program, course);
                    this.link(course, "Programs", program);
                    this.link(course, "Conflict sets", row);
                }
            }
        }
        for (const prepared of [false, true]) for (const item of data.values("anti_conflict", prepared)) {
            const row = this.add("anticonflicts", [item.department,item.program,item.name,prepared ? "prepared" : "input"],
                `${item.name} · ${item.section} · ${priority(item.priority)} · ${prepared ? "Prepared" : "Input"}`);
            const section = prepared ? key("meetings",item.section) : key("sections",meetingOwner(item.section));
            this.own(key("programs",item.department,item.program),row);
            this.link(section, "Anti-conflict", row);
            this.link(row, "Source section", section);
            this.link(row, "Target courses", ...item.courses.map((id) => key("courses", id)));
            this.link(row, "Target sections", ...item.sections.map((id) => prepared ? key("meetings",id) : key("sections",meetingOwner(id))));
        }
        for (const item of data.values("section_conflict", true)) {
            const row = this.add("sectionconflicts", [item.first, item.second, ...(item.first_meetings.length ? ["group"] : [])],
                `${item.first} / ${item.second} · ${priority(item.priority)}`);
            const pair = [item.first, item.second, ...item.first_meetings, ...item.second_meetings].map(id => key(prepared.has(id) ? "meetings" : "sections", id));
            this.link(row, "Sections", ...pair);
            for (const section of pair) this.link(section, "Prepared conflicts", row);
        }
        for (const item of data.values("diagnostic")) {
            const row = this.add("diagnostics", [item.section, item.faculty ?? "", item.code, item.detail],
                item.detail, [detail("Code", item.code)]);
            for (const owner of [key(prepared.has(item.section) ? "meetings" : "sections", item.section), key("faculty", item.faculty ?? "")]) {
                this.link(owner, "Diagnostics", row);
            }
        }
    }

    inputs<K extends InputKind>(scope: Scope, kind: K): InputRow<K>[] {
        const visible = this.visible(scope);
        const rows = this.data.values(kind).map(value => ({ ref: refOf(kind, value), value }));
        if (!visible) return structuredClone(rows);
        const ids: Record<InputKind, Kind> = {
            department: "departments", program: "programs", course: "courses", building: "buildings",
            room: "rooms", room_tag: "roomtags", slot: "timeslots", slot_tag: "slottags",
            faculty: "faculty", availability: "faculty", preferences: "faculty", section: "sections",
            section_meeting: "sections", meeting: "meetings", conflict_group: "conflicts", student_group: "studentgroups", anti_conflict: "sections",
        };
        return structuredClone(rows.filter(({ ref, value }) => {
            if (ref.kind === "anti_conflict" && "program" in value) return visible.has(key("anticonflicts",value.department,value.program,ref.key,"input"));
            if ("program" in value) return visible.has(key(ids[kind], value.department, value.program, value.name));
            if (kind === "program" && "department" in value) return visible.has(key("programs", value.department, ref.key));
            const id = kind === "section_meeting" ? meetingOwner(ref.key) : ref.key;
            return visible.has(key(ids[kind], id));
        }));
    }

    timetable(scope: Scope): Timetable {
        const visible = this.visible(scope);
        return structuredClone({
            placement: this.placed ? "active" : "absent",
            sections: this.timetableSections.filter(s => !visible || visible.has(key("sections", s.section.code))),
            meetings: this.timetableMeetings.filter(m => !visible || visible.has(key("meetings", m.meeting.code))),
        });
    }

    workloads(scope: Scope): FacultyWorkload[] {
        const visible = this.visible(scope);
        return structuredClone([...this.reports.values()].filter(r => !visible || visible.has(key("faculty", r.faculty))));
    }

    lints(scope: Scope): Lint[] {
        const visible = this.visible(scope);
        const sectionSubjects = new Set<string>();
        for (const id of visible ?? []) {
            for (const primary of this.rows.get(id)?.links.get("Primary section") ?? []) sectionSubjects.add(primary);
        }
        return structuredClone(this.findings.filter(({ subject }) => {
            const kind = subject.kind === "meeting" ? "meetings" : subject.kind === "section" ? "sections" : subject.kind === "course" ? "courses" : "faculty";
            const id = key(kind, subject.key);
            return !visible || visible.has(id) || sectionSubjects.has(id);
        }));
    }

    scopes(): Scope[] {
        const scopes: Scope[] = [
            { level: "college" },
            ...this.departments.map(({ name }): Scope => ({ level: "department", department: name })),
            ...this.programs.map(({ department, name }): Scope => ({ level: "program", department, program: name })),
            ...this.faculty.map(({ name }): Scope => ({ level: "faculty", faculty: name })),
        ];
        return scopes.sort((a, b) => order(scopeLabel(a), scopeLabel(b)));
    }

    inspect(scope: Scope, { kind, terms = [] }: Query): Inspection[] {
        const visible = this.visible(scope);
        const filters = terms.map((term) => term.toLowerCase());
        return [...this.rows.values()].filter((row) => row.kind === kind && (!visible || visible.has(row.key))
            && filters.every((term) => row.summary.toLowerCase().includes(term))).sort(byKey).map((row) => ({
            ...this.item(row),
            details: row.details.filter(({ label }) => scope.level === "college" ||
                (label !== "Score" && label !== "Unplaced count")).map(({ label, values }) => ({ label, values: [...values] })),
            related: [...row.links].flatMap(([label, targets]) => {
                const items = [...targets].flatMap((target) => {
                    const item = this.rows.get(target);
                    return item && (!visible || visible.has(target)) ? [this.item(item)] : [];
                }).sort(byKey);
                return items.length ? [{ label, items }] : [];
            }),
        }));
    }

    private visible(scope: Scope): Set<string> | null {
        if (scope.level === "college") return null;
        const owner = scope.level === "department" ? key("departments", scope.department)
            : scope.level === "program" ? key("programs", scope.department, scope.program)
            : key("faculty", scope.faculty);
        if (!this.rows.has(owner)) return new Set();
        const visible = new Set([owner, ...(this.owned.get(owner) ?? [])]);

        for (const id of [...visible]) {
            for (const label of ["Meetings"]) {
                for (const target of this.rows.get(id)?.links.get(label) ?? []) visible.add(target);
            }
        }
        // Scope membership starts from ownership or program selectors, even
        // when a course is outside that program's home department. Shared
        // resources are included only when used by a visible section.
        for (const id of [...visible]) {
            const row = this.rows.get(id);
            if (row?.kind !== "sections" && row?.kind !== "meetings" && row?.kind !== "faculty" && row?.kind !== "courses") continue;
            for (const [label, targets] of row.links) {
                if (["Course", "Placement", "Diagnostics", "Room tags", "Time tags",
                    "Explicit rooms", "Explicit times", "Eligible rooms", "Eligible times", "Anti-conflict"].includes(label)
                    || (scope.level === "program" && label === "Faculty")) {
                    for (const target of targets) visible.add(target);
                }
            }
        }
        for (const id of [...visible]) {
            const row = this.rows.get(id);
            const labels = row?.kind === "placements" ? ["Time", "Room"] :
                row?.kind === "faculty" ? ["Diagnostics"] : [];
            for (const label of labels) {
                for (const target of row?.links.get(label) ?? []) visible.add(target);
            }
        }
        for (const id of [...visible]) {
            for (const building of this.rows.get(id)?.links.get("Building") ?? []) visible.add(building);
        }
        for (const row of this.rows.values()) {
            if (row.kind === "sectionconflicts" && [...row.links.get("Sections") ?? []].every((section) => visible.has(section))) {
                visible.add(row.key);
            }
        }
        // Term metadata is available in a scope. College-wide totals are
        // exposed via the connection summary rather than this scoped row.
        for (const row of this.rows.values()) if (row.kind === "term") visible.add(row.key);
        return visible;
    }

    private item({ key, summary }: Row): Item {
        return { key, summary };
    }

    private add(kind: Kind, id: string[], summary: string, details: Detail[] = []): string {
        const idKey = key(kind, ...id);
        this.rows.set(idKey, {
            key: idKey, summary: summary.replace(/[\r\n]+/g, " "), kind,
            details: details.filter(({ values }) => values.length), links: new Map(),
        });
        return idKey;
    }

    private link(source: string, label: string, ...targets: string[]): void {
        const row = this.rows.get(source);
        if (!row || !targets.length) return;
        const links = row.links.get(label) ?? new Set<string>();
        for (const target of targets) links.add(target);
        row.links.set(label, links);
    }

    private own(owner: string, row: string): void {
        const children = this.owned.get(owner) ?? new Set<string>();
        children.add(row);
        this.owned.set(owner, children);
        const kind = this.rows.get(row)?.kind;
        if (kind) this.link(owner, kind[0].toUpperCase() + kind.slice(1), row);
    }
}

export function scopeLabel(scope: Scope): string {
    switch (scope.level) {
        case "college": return "College";
        case "department": return scope.department;
        case "program": return `${scope.program} (${scope.department})`;
        case "faculty": return scope.faculty;
    }
}
