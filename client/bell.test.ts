import { expect, test } from "bun:test";
import { Draft } from "./draft";
import { buildInput } from "./inputs";
import { collectLints } from "./lints";
import { Dataset, type Records } from "./records";
import { sectionDetails } from "./section";

test("lab defaults need a compatible room or an unambiguous course pattern", () => {
    const draft = new Draft("batch", "Fall");
    const lookup = () => undefined;
    const course = "BIOL 2425";
    const odd = "110 minute lab core odd-hour starts";
    draft.stage({ action: "add", ref: { kind: "course", key: course }, fields: {
        schedule_type: "lab_with_credit", minimum_contact_hours: 2, maximum_contact_hours: 2,
    } }, lookup);
    draft.stage({ action: "add", ref: { kind: "slot_tag", key: odd }, fields: {} }, lookup);
    function add(suffix: string, fields: Partial<Records["section"]>) {
        const ref = { kind: "section", key: course + "-" + suffix } as const;
        draft.stage({ action: "add", ref, fields: { course, rooms: ["SET 214"], ...fields } }, lookup);
        const result = draft.value(ref, lookup);
        if (result?.kind !== "section") throw new Error("Missing section");
        return result.value.slot_tags;
    }
    expect(add("01", {})).toEqual([odd]);
    expect(add("02", { rooms: [] })).toEqual([]);
    expect(add("03", { rooms: ["SET 214", "SET 101"] })).toEqual([]);
    expect(add("04", { slots: [] })).toEqual([]);
    expect(add("05", { delivery_method: "online" })).toEqual([]);
    expect(add("06B", {})).toEqual([]);
    expect(add("07H", {})).toEqual([]);
    expect(add("08", { room_tags: ["more"] })).toEqual([]);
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
        data.apply(["section", "prepared_section"].map(group => ({
            path: [group, code], before: null,
            after: { section: { ...section.value, slots: group === "section" ? slots : prepared, slot_tags } },
        })));
        return collectLints(data).map(l => l.kind);
    }
    expect(findings([a])).toContain("section.narrow_slot_tag");
    expect(findings([], [odd], [a])).not.toContain("section.narrow_slot_tag");
    expect(findings([a,c])).toContain("section.mixed_slot_patterns");
    const mixed = findings([a,d]);
    expect(mixed).toContain("section.mixed_contact_times");
    expect(mixed).toContain("section.contact_time");
    expect(mixed).not.toContain("section.narrow_slot_tag");
});

test("every seed pattern agrees with the client and preserves the historical meeting", () => {
    const result = Bun.spawnSync(["python3", new URL("../data/term-plan.py", import.meta.url).pathname]);
    if (result.exitCode) throw new Error(result.stderr.toString());
    const plan: {
        records: Pick<{ [K in keyof Records]: Records[K][] }, "course" | "section" | "slot_tag">;
        patterns: { section: string; slot: string; band: keyof ReturnType<typeof sectionDetails>["tags"] | "outside";
            expected_minutes: number | null }[];
    } = JSON.parse(result.stdout.toString());
    const courses = new Map(plan.records.course.map(c => [c.code, c]));
    const sections = new Map(plan.records.section.map(s => [s.code, s]));
    const tags = new Map(plan.records.slot_tag.map(t => [t.name, t.slots]));
    expect(plan.patterns.length).toBeGreaterThan(400);
    for (const p of plan.patterns) {
        const s = sections.get(p.section)!;
        const details = sectionDetails({ ...s, room_tags: [] }, courses.get(s.course));
        const split = plan.records.section.some(other => other.meeting_of === s.code && other.counts_toward_contact !== false);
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
