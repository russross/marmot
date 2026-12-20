import { expect, test } from "bun:test";
import { buildInput } from "./inputs";
import { Draft } from "./draft";
import { sectionDetails } from "./section";
import { collectLints, facultyWorkloads } from "./lints";
import { Dataset, type Records, type RecordValue } from "./records";
import { InspectionIndex } from "./inspection";

test("workload shares, missing totals, aliases and SI contact time", () => {
    const data = new Dataset();
    function put<K extends keyof Records>(kind: K, id: string, value: Records[K], prepared = false) {
        data.apply([{ path: [prepared ? `prepared_${kind}` : kind, id], before: null, after: { [kind]: value } as unknown as RecordValue }]);
    }
    for (const name of ["Ada", "Ben", "Eve"]) {
        put("faculty", name, { name, department: "CS", employee_number: null, phone: null,
            planned: null, first_name: null, middle_initial: null, last_name: null, position: null, releases: [],
            minimum_workload_credits: 4, maximum_workload_credits: 5 });
    }
    const primary: Records["section"] = { allocations: [], code: "CS 1000-01B", course: "CS 1000",
        faculty: ["Ada", "Ben"], credit_hours: 3, unscheduled: false,
        enrollment_term: null, historical_enrollment: null, workload_credits: 6, campus: null, contact_hours: null, schedule_type: null, enrollment_classification: null, delivery_method: null, seats_capacity: null, waitlist_capacity: null };
    put("section", primary.code, primary);
    put("section", "alias", { ...primary, code: "alias", workload_credits: 0 });
    put("section", "unknown", { ...primary, code: "unknown", faculty: ["Ben"], workload_credits: null });
    const key = primary.code+".2";
    const si = buildInput({action:"add",ref:{kind:"meeting",key},fields:{contact_hours:1,schedule_type:"si",slots:["short"]}},undefined);
    const link = buildInput({action:"add",ref:{kind:"section_meeting",key},fields:{meeting:key,counts_toward_contact:false}},undefined);
    if (si.kind!=="meeting" || link.kind!=="section_meeting") throw new Error("Missing SI records");
    put("meeting",key,si.value);
    put("section_meeting",key,link.value);
    put("prepared_meeting",key,{...si.value,faculty:[],listings:[primary.code],owner:primary.code,credit_hours:null,
        department:"CS",preference_faculty:[],reserves_room:false,room_penalties:[],room_shares:[],contained_by:null});
    put("slot", "short", { name: "short", days: 1, start: 600, duration: 50 });
    const lints = collectLints(data);
    expect(lints.filter(l => l.kind === "faculty.below_minimum").map(l => l.subject.key)).toEqual(["Ada", "Eve"]);
    expect(lints.find(l => l.subject.key === "Ada")?.message).toContain("3 workload credits");
    expect(lints.filter(l => l.kind === "section.unknown_workload").map(l => l.subject.key)).toEqual(["unknown"]);
    expect(lints.find(l => l.kind === "section.contact_time")?.message).toContain("expected 100");
    for (const f of data.values("faculty")) {
        put("faculty", f.name, { ...f, releases: [{description:"Chair", credits: 1}, {description:"Grant", credits: f.name === "Ben" ? 2 : 0.5}] });
    }
    const index = new InspectionIndex(data);
    expect(index.workloads({level:"faculty", faculty:"Ada"})).toEqual([expect.objectContaining({
        faculty:"Ada", minimum:4, maximum:5, teachingCredits:3, releaseCredits:1.5, total:4.5, incomplete:false,
    })]);
    const findings = index.lints({level:"college"}).filter(l => l.kind.startsWith("faculty."));
    expect(findings.map(l => [l.kind, l.subject.key])).toEqual([["faculty.above_maximum","Ben"],["faculty.below_minimum","Eve"]]);
    expect(findings[0].message).toContain("at least 6");
    expect(index.lints({ level: "faculty", faculty: "Ada" }).some(l => l.subject.key === "unknown")).toBe(false);
    put("section", primary.code, { ...primary, workload_credits: 3, allocations: [{faculty:"Ada",credits:2}] });
    const shares = facultyWorkloads(data);
    expect(shares.get("Ada")?.teachingCredits).toBe(2);
    expect(shares.get("Ben")?.teachingCredits).toBe(1.5);
    expect(collectLints(data).find(l => l.kind === "section.workload_override" && l.subject.key === primary.code)?.message).toContain("Total 3.5");
    put("section", primary.code, { ...primary, workload_credits: 3, allocations: [{faculty:"Ada",credits:1.5}] });
    const message = collectLints(data).find(l => l.kind === "section.workload_override" && l.subject.key === primary.code)?.message;
    expect(message).toContain("Ada 1.5 (override)");
    expect(message).toContain("Ben 1.5 (default)");
    put("section", primary.code, { ...primary, allocations: [{faculty:"Ada",credits:0}] });
    expect(facultyWorkloads(data).get("Ada")?.teachingCredits).toBe(0);

});

test("section defaults remain live and decisions have distinct findings", () => {
    const draft = new Draft("batch", "Fall");
    const lookup = () => undefined;
    const ref = { kind: "section", key: "CS 1000-01" } as const;
    const course = { kind: "course", key: "CS 1000" } as const;
    const tag = "3 credit bell schedule";
    draft.stage({ action: "add", ref: course, fields: {
        minimum_credits: 1, maximum_credits: 3, minimum_contact_hours: 3, maximum_contact_hours: 3,
        schedule_type: "lecture", delivery_method: "in_person_and_online", workload_credits: 3,
    } }, lookup);
    draft.stage({ action: "add", ref: { kind: "slot_tag", key: tag }, fields: {} }, lookup);
    draft.stage({ action: "add", ref, fields: { course: course.key, credit_hours: 2, delivery_method: "in_person" } }, lookup);
    const c = draft.value(course, lookup);
    const s = draft.value(ref, lookup);
    if (c?.kind !== "course" || s?.kind !== "section") throw new Error("Missing inputs");
    const meeting = {kind:"meeting",key:ref.key+".1"} as const;
    draft.stage({action:"add",ref:meeting,fields:{}},lookup);
    const m = draft.value(meeting,lookup);
    if (m?.kind !== "meeting") throw new Error("Missing meeting");
    expect(m.value.slot_tags).toEqual([tag]);
    expect(s.value.workload_credits).toBeNull();
    expect(sectionDetails(s.value, { ...c.value, workload_credits: 4 }).workload).toBe(4);
    const data = new Dataset();
    data.apply([
        { path: ["course", course.key], before: null, after: { course: c.value } },
        { path: ["section", ref.key], before: null, after: { section: { ...s.value, workload_credits: 0 } } },
    ]);
    const kinds = collectLints(data).map(l => l.kind);
    expect(kinds.filter(k => k === "section.clarification")).toHaveLength(2);
    expect(kinds).toContain("section.override");
    expect(kinds).toContain("section.unknown_enrollment_classification");
    expect(kinds).not.toContain("section.unknown_workload");
    const lab = { ...s.value, schedule_type: "lab_with_credit" };
    expect(sectionDetails(lab, c.value).minutes).toBe(170);
    expect(sectionDetails({ ...lab, contact_hours: 2 }, c.value).minutes).toBe(110);
});

test("inactive requests keep their authored position without duplicate selector findings", () => {
    const data = new Dataset();
    const request = { kind: 4, section: null, slot: null, other_faculty: null, minutes: null, targets: [], effective_priority: null };
    const preferences = { faculty: "Ada", days: 3, requests: [request, request,
        { ...request, kind: 8, section: "CS 1000-01", targets: ["lab"] }] };
    data.apply([
        { path: ["preferences", "Ada"], before: null, after: { preferences } },
        { path: ["prepared_preferences", "Ada"], before: null, after: { preferences: { ...preferences,
            requests: [{ ...request, effective_priority: 12 }, ...preferences.requests.slice(1)] } } },
    ]);
    const findings = collectLints(data);
    expect(findings.filter(l => l.kind === "preference.unmatched_target")).toHaveLength(1);
    const inactive = findings.filter(l => l.kind === "preference.inactive");
    expect(inactive).toHaveLength(1);
    expect(inactive[0].message).toContain("request 2 (Spread classes evenly across days)");
    expect(inactive[0].subject).toEqual({ kind: "faculty", key: "Ada" });
});
