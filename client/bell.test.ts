import { expect, test } from "bun:test";
import { borrowed_rooms } from "../data/overrides.json";
import { Draft } from "./draft";
import { buildInput } from "./inputs";
import { collectLints } from "./lints";
import { Dataset, type Records } from "./records";
import { sectionDetails, addSection, meetingOwner, shareMeeting } from "./section";

test("lab defaults need a compatible room or an unambiguous course pattern", () => {
    const draft = new Draft("batch", "Fall");
    const lookup = () => undefined;
    const course = "BIOL 2425";
    const odd = "110 minute lab core odd-hour starts";
    draft.stage({ action: "add", ref: { kind: "course", key: course }, fields: {
        schedule_type: "lab_with_credit", minimum_contact_hours: 2, maximum_contact_hours: 2,
    } }, lookup);
    draft.stage({ action: "add", ref: { kind: "slot_tag", key: odd }, fields: {} }, lookup);
    function add(suffix: string, fields: Partial<Records["meeting"]>, listing: Partial<Records["section"]> = {}) {
        const code = course + "-" + suffix;
        for (const write of addSection(code, { course, ...listing }, { rooms:["SET 214"], ...fields })) draft.stage(write,lookup);
        const result = draft.value({kind:"meeting",key:code+".1"}, lookup);
        if (result?.kind !== "meeting") return undefined;
        return result.value.slot_tags;
    }
    expect(add("01", {})).toEqual([odd]);
    expect(add("02", { rooms: [] })).toEqual([]);
    expect(add("03", { rooms: ["SET 214", "SET 101"] })).toEqual([]);
    expect(add("04", { slots: [] })).toEqual([]);
    expect(add("05", {}, { delivery_method: "online" })).toEqual([]);
    expect(add("06B", {})).toEqual([]);
    expect(add("07H", {})).toEqual([]);
    expect(add("08", { room_tags: ["more"] })).toEqual([]);
    expect(add("09", { slot_tags: [] })).toEqual([]);
    expect(add("10", {}, { unscheduled: true })).toBeUndefined();
    draft.stage(shareMeeting(course+"-12.1",course+"-01.1","Shared lecture"),lookup);
    expect(draft.value({kind:"meeting", key:course+"-12.1"},lookup)).toBeUndefined();
    expect(add("13", { rooms: ["SET 101"] })).toEqual([]); // Compatible tag absent from term.
    const ref = { kind: "meeting", key: course + "-02.1" } as const;
    draft.stage({ action: "edit", ref, fields: { rooms: ["SET 214"] } }, lookup);
    const edited = draft.value(ref, lookup);
    if (edited?.kind !== "meeting") throw new Error("Missing edit");
    expect(edited.value.slot_tags).toEqual([]);
});

test("bell rules distinguish inherited bounds, SI, course exceptions and lab conditions", () => {
    const base = buildInput({ action: "add", ref: { kind: "section", key: "CS 1000-01" }, fields: {} }, undefined);
    const course = buildInput({ action: "add", ref: { kind: "course", key: "CS 1000" }, fields: {
        minimum_contact_hours: 3, maximum_contact_hours: 3, minimum_credits: 1, maximum_credits: 4,
        schedule_type: "lecture", workload_credits: 5, delivery_method: "in_person_and_online",
    } }, undefined);
    if (base.kind !== "section" || course.kind !== "course") throw new Error("Missing inputs");
    const s = { ...base.value, course: course.value.code };
    expect(sectionDetails(s, course.value)).toMatchObject({
        credits: null, hours: 3, minutes: 150, workload: 5, delivery: null, defaultCore: "3 credit bell schedule",
    });
    expect(sectionDetails(s, { ...course.value, maximum_contact_hours: 4 }).minutes).toBeNull();
    expect(sectionDetails({ ...s, contact_hours: 0, workload_credits: 0, credit_hours: 0 }, course.value))
        .toMatchObject({ credits: 0, hours: 0, minutes: 0, workload: 0, tags: {} });
    const input = buildInput({action:"add",ref:{kind:"meeting",key:s.code+".2"},fields:{schedule_type:"si"}},undefined);
    if (input.kind !== "meeting") throw new Error("Missing SI");
    const si = input.value;
    expect(sectionDetails(s,course.value,si)).toMatchObject({
        credits: null, hours: 1, minutes: 50, workload: 5, defaultCore: "1 credit bell schedule",
    });
    expect(sectionDetails({ ...s, code: s.code+"A" },course.value,si)).toMatchObject({ minutes: 100, tags: {} });
    expect(sectionDetails(s,course.value,{ ...si, contact_hours: 2 })).toMatchObject({ minutes: 100, tags: {} });
    expect(sectionDetails(s,course.value,{ ...si, schedule_type: null }).minutes).toBe(150);
    const lab = { ...s, schedule_type: "lab_with_credit", contact_hours: 1, credit_hours: 0.5, enrollment_classification: "C-11" };
    expect(sectionDetails(lab).minutes).toBe(110);
    expect(sectionDetails({ ...lab, credit_hours: 1 }).minutes).toBe(50);
    expect(sectionDetails({ ...lab, enrollment_classification: "C-1" }).minutes).toBe(50);
    expect(sectionDetails({ ...lab, schedule_type: "lab_no_credit" }).defaultCore).toBeUndefined();
    expect(sectionDetails({ ...lab, schedule_type: "lab_no_credit", contact_hours: 2 }).minutes).toBe(110);
    expect(sectionDetails({ ...lab, course: "BIOL 2065", contact_hours: 3 }).minutes).toBe(180);
    expect(sectionDetails({ ...lab, course: "BIOL 2065", contact_hours: 4 }).minutes).toBe(220);
    for (const [course, schedule_type, contact_hours, minutes] of [
        ["GEO 1115", "lab_with_credit", 4, 170], ["CS 4991R", "lecture", 0.5, 50], ["SE 4930R", "internship", 3, 120],
    ] as const) {
        expect(sectionDetails({ ...s, course, schedule_type, contact_hours })).toMatchObject({ minutes, tags: {} });
    }
});

test("narrow selectors, incompatible starts and mixed minutes have separate findings", () => {
    const data = new Dataset();
    const code = "LAB 1000-01";
    const section = buildInput({ action: "add", ref: { kind: "section", key: code },
        fields: { schedule_type: "lab_with_credit", contact_hours: 2 } }, undefined);
    if (section.kind !== "section") throw new Error("Missing section");
    const odd = "110 minute lab core odd-hour starts";
    const even = "110 minute lab core even-hour starts";
    const a = "M0900+110", b = "T0900+110", c = "M1000+110", d = "T0900+50";
    for (const [name, slots] of [[odd, [a,b]], [even, [c]]] as const) {
        data.apply([{ path: ["slot_tag", name], before: null, after: { slot_tag: { name, slots: [...slots] } } }]);
    }
    for (const name of [a,b,c,d]) {
        const slot = { name, days: name.startsWith("M") ? 1 : 2, start: name === c ? 600 : 540, duration: name === d ? 50 : 110 };
        data.apply([{ path: ["slot", name], before: null, after: { slot } }]);
    }
    function findings(slots: string[], slot_tags: string[] = [], prepared = slots) {
        if (section.kind !== "section") throw new Error("Missing section");
        const key = code+".1";
        const meeting = buildInput({action:"add",ref:{kind:"meeting",key},fields:{slots,slot_tags}},undefined);
        const link = buildInput({action:"add",ref:{kind:"section_meeting",key},fields:{meeting:key}},undefined);
        if (meeting.kind!=="meeting" || link.kind!=="section_meeting") throw new Error("Missing records");
        data.apply([
            {path:["section",code],before:null,after:{section:section.value}},
            {path:["meeting",key],before:null,after:{meeting:meeting.value}},
            {path:["section_meeting",key],before:null,after:{section_meeting:link.value}},
            {path:["prepared_meeting",key],before:null,after:{prepared_meeting:{
                ...meeting.value,slots:prepared,owner:code,department:"LAB",faculty:[],listings:[code],
                room_penalties:[],credit_hours:null,preference_faculty:[],reserves_room:false,room_shares:[],contained_by:null,
            }}},
        ]);
        return collectLints(data).map(l => l.kind);
    }
    expect(findings([a])).toContain("section.narrow_slot_tag");
    expect(findings([a,b])).toContain("section.nonstandard_slot_tag");
    expect(collectLints(data).find(l => l.kind === "section.nonstandard_slot_tag")?.message).toContain(odd);
    expect(findings([d])).toContain("section.nonstandard_slot_tag");
    expect(collectLints(data).find(l => l.kind === "section.nonstandard_slot_tag")?.message).not.toContain(odd);
    expect(findings([], [odd], [a])).not.toContain("section.narrow_slot_tag");
    expect(findings([a,c])).toContain("section.mixed_slot_patterns");
    const mixed = findings([a,d]);
    expect(mixed).toContain("section.mixed_contact_times");
    expect(mixed).toContain("section.contact_time");
    expect(mixed).not.toContain("section.narrow_slot_tag");
    section.value.contact_hours = null;
    const unknown = findings([a,d]);
    expect(unknown).toContain("section.mixed_contact_times");
    expect(unknown).not.toContain("section.contact_time");
});

test("every seed pattern agrees with the client and preserves the historical meeting", () => {
    const result = Bun.spawnSync(["python3", new URL("../data/term-plan.py", import.meta.url).pathname]);
    if (result.exitCode) throw new Error(result.stderr.toString());
    const plan: {
        records: Pick<{ [K in keyof Records]: Records[K][] }, "course" | "section" | "slot_tag" | "meeting" | "section_meeting">;
        assignments: { section: string; slot: string; room: string | null }[];
        patterns: { section: string; slot: string; room: string | null; band: keyof ReturnType<typeof sectionDetails>["tags"] | "outside";
            expected_minutes: number | null }[];
    } = JSON.parse(result.stdout.toString());
    const courses = new Map(plan.records.course.map(c => [c.code, c]));
    const sections = new Map(plan.records.section.map(s => [s.code, s]));
    const tags = new Map(plan.records.slot_tag.map(t => [t.name, t.slots]));
    const activities = new Set(plan.records.section_meeting.map(link => link.meeting));
    const physical = plan.records.meeting.filter(m => activities.has(m.code));
    const options = new Map(plan.records.meeting.map(m => [m.code, m]));
    expect([...options.keys()].sort()).toEqual(plan.records.section_meeting.map(link => link.code).sort());
    for (const link of plan.records.section_meeting) {
        if (link.code === link.meeting) continue;
        const local = options.get(link.code)!;
        const common = options.get(link.meeting)!;
        expect([local.rooms, local.slots, local.slot_tags, local.requires_room]).toEqual(
            [common.rooms, common.slots, common.slot_tags, common.requires_room]);
    }
    expect(plan.patterns.map(p => p.section).sort()).toEqual(physical.map(s => s.code).sort());
    const placements = new Map(plan.assignments.map(a => [a.section, a]));
    expect(placements.size).toBeLessThan(physical.length);
    expect(physical.length).toBeGreaterThan(400);
    for (const p of plan.patterns) {
        const s = physical.find(m => m.code === p.section)!;
        const listing = sections.get(meetingOwner(s.code))!;
        const placement = placements.get(p.section);
        if (placement) expect([placement.slot, placement.room]).toEqual([p.slot, p.room]);
        if (p.room && borrowed_rooms.includes(p.room)) {
            expect(s.rooms).toEqual([p.room]);
            expect(s.slots).toEqual([p.slot]);
            expect(s.slot_tags).toEqual([]);
        }
        const details = sectionDetails(listing, courses.get(listing.course), { ...s, room_tags: [] });
        const split = !s.schedule_type && plan.records.section_meeting.filter(link =>
            meetingOwner(link.code) === listing.code && link.counts_toward_contact !== false).length > 1;
        if (!split) expect(details.minutes, s.code).toBe(p.expected_minutes);
        else expect(p.expected_minutes).toBeNull();
        if (s.slots.length) {
            expect(s.slots, s.code).toEqual([p.slot]);
            continue;
        }
        expect(s.slot_tags, s.code).toHaveLength(1);
        const [tag] = s.slot_tags;
        expect(tags.get(tag), s.code).toContain(p.slot);
        expect(p.band === "outside" ? [] : details.tags[p.band], s.code).toContain(tag);
    }
}, 15000);

test("equivalent rotation sets leave the course draft empty", () => {
    const ref = { kind: "course", key: "CS 1000" } as const;
    const original = buildInput({ action: "add", ref, fields: {
        rotations: ["fall", "spring"], rotation_details: ["fall_even", "spring_odd"],
    } }, undefined);
    const draft = new Draft("batch", "Fall");
    draft.stage({ action: "edit", ref, fields: {
        rotations: ["spring", "fall", "spring"], rotation_details: ["spring_odd", "fall_even", "fall_even"],
    } }, () => original);
    expect(draft.empty).toBe(true);
});
