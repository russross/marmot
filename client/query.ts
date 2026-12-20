import { collectLints, facultyWorkloads } from "./lints";
import { QueryGraph } from "./generated/marmot_browser.js";
import { fields } from "./catalog";
import { inputKinds, refOf, type InputKind, type InputRef } from "./inputs";
import type { Dataset, Records } from "./records";

export const links = {
    faculty: {
        workload: "workload",
        preferenceMeetings: "prepared_meeting",
        teaches: "section",
        home: "department",
        attends: "prepared_meeting",
        preferences: "preferences",
        availability: "availability",
    },
    department: {
        faculty: "faculty",
        sections: "section",
        courses: "course",
        programs: "program",
        allocatedRooms: "room",
    },
    program: {
        sections: "section",
        courses: "course",
        owner: "department",
        conflicts: "conflict_group",
        antiConflicts: "anti_conflict",
        students: "student_group",
    },
    footnote: { listing: "section" },
    section: {
        footnotes: "footnote",
        instructors: "faculty",
        offering: "course",
        owner: "department",
        programs: "program",
        memberships: "section_meeting",
        ownedMeetings: "meeting",
    },
    course: { sections: "section", programs: "program", owner: "department" },
    section_meeting: { explicitRooms: "room", explicitSlots: "slot", roomTags: "room_tag", slotTags: "slot_tag", physical: "meeting", listing: "section", join: "prepared_join" },
    meeting: {
        memberships: "section_meeting",
        join: "prepared_join",
        prepared: "prepared_meeting",
        owner: "section",
        assignment: "assignment",
        effectiveAssignment: "effective_assignment",
        violations: "violation",
        conflicts: "section_conflict",
        explicitRooms: "room",
        explicitSlots: "slot",
        roomTags: "room_tag",
        slotTags: "slot_tag",
    },
    prepared_join: { schedule: "meeting", manager: "department", components: "section_meeting" },
    prepared_meeting: {
        preferenceFaculty: "faculty",
        source: "meeting",
        eligibleRooms: "room",
        eligibleSlots: "slot",
        attendees: "faculty",
    },
    availability: { blockedSlots: "slot" },
    room_tag: { rooms: "room" },
    slot_tag: { slots: "slot" },
    violation: { meetings: "meeting" },
    section_conflict: { meetings: "meeting" },
    effective_assignment: { physical: "meeting", room: "room", slot: "slot" },
    room: { tags: "room_tag", allocatedTo: "department", eligibleMeetings: "prepared_meeting", building: "building" },
    building: { rooms: "room" },
    slot: { tags: "slot_tag", eligibleMeetings: "prepared_meeting" },
    assignment: { physical: "meeting", room: "room", slot: "slot" },
    conflict_group: {
        descendants: "conflict_group",
        includes: "conflict_group",
        includedBy: "conflict_group",
        program: "program",
    },
    anti_conflict: { program: "program" },
    student_group: { program: "program" },
} as const;
export type Kind = keyof Records;
type Field<K extends Kind> = keyof Records[K] & string;
type Edge<K extends Kind> = K extends keyof typeof links ? keyof (typeof links)[K] & string : never;
type Target<K extends Kind, E extends Edge<K>> = K extends keyof typeof links ? (typeof links)[K][E] & Kind : never;
export type Ref<K extends Kind = Kind> = K extends InputKind ? InputRef<K> : { kind: K; key: string };
type Row<K extends Kind, F extends Field<K>> = { ref: Ref<K>; fields: Pick<Records[K], F> };
type Step =
    | { prefix: { field: string; value: string } }
    | { via: string }
    | { where: { field: string } & Partial<Record<"eq" | "le" | "ge" | "lt" | "gt", unknown>> }
    | { exists: string; other: Expression }
    | { op: "union" | "intersect" | "difference"; other: Expression };
export type Expression = {
    from: { kind: Kind; key?: string; department?: string; program?: string };
    steps: readonly Step[];
    count?: boolean;
    select?: readonly string[];
    include?: Record<string, readonly string[]>;
};
export class Query<K extends Kind, R> {
    declare readonly resultType?: R;
    constructor(readonly expression: Expression) {}
    include<E extends Edge<K>, F extends Field<Target<K, E>>>(edge: E, ...names: F[]) {
        if (Object.hasOwn(this.expression.include ?? {}, edge)) throw Error("Duplicate inclusion");
        return new Query<K, R & { [P in E]: Row<Target<K, E>, F>[] }>({
            ...this.expression,
            include: { ...this.expression.include, [edge]: names },
        });
    }
    toJSON() {
        return this.expression;
    }
}
export class Selection<K extends Kind> {
    declare readonly kind: K;
    constructor(readonly expression: Expression) {}
    private step<T extends Kind>(step: Step) {
        return new Selection<T>({ ...this.expression, steps: [...this.expression.steps, step] });
    }
    via<E extends Edge<K>>(via: E) {
        return this.step<Target<K, E>>({ via });
    }
    eq<F extends Field<K>>(field: F, eq: Records[K][F]) {
        return this.step<K>({ where: { field, eq } });
    }
    prefix<F extends Field<K>>(field: F, value: NonNullable<Records[K][F]> extends string ? string : never) {
        return this.step<K>({ prefix: { field, value } });
    }
    compare<F extends Field<K>>(
        field: F,
        op: "lt" | "le" | "gt" | "ge",
        value: NonNullable<Records[K][F]> extends string | number ? NonNullable<Records[K][F]> : never,
    ) {
        return this.step<K>({ where: { field, [op]: value } });
    }
    exists<E extends Edge<K>>(edge: E, other: Selection<Target<K, E>>) {
        return this.step<K>({ exists: edge, other: other.expression });
    }
    count() {
        return new Query<K, number>({ ...this.expression, count: true });
    }
    intersect(other: Selection<K>) {
        return this.step<K>({ op: "intersect", other: other.expression });
    }
    union(other: Selection<K>) {
        return this.step<K>({ op: "union", other: other.expression });
    }
    difference(other: Selection<K>) {
        return this.step<K>({ op: "difference", other: other.expression });
    }
    select(): Query<K, Row<K, never>>;
    select<F extends Field<K>>(...names: F[]): Query<K, Row<K, F>>;
    select(...names: string[]) {
        return new Query<K, Row<K, Field<K>>>({ ...this.expression, select: names });
    }
    selectAll() {
        return new Query<K, Row<K, Field<K>>>(this.expression);
    }
}
export function from<K extends Kind>(kind: K, key?: string) {
    return new Selection<K>({ from: { kind, key }, steps: [] });
}
export function at<K extends Kind>(ref: Ref<K> & { kind: K }) {
    return new Selection<K>({ from: ref, steps: [] });
}

export class Graph {
    private readonly graph: QueryGraph;
    constructor(data: Dataset, violations: readonly Records["violation"][]) {
        const workloads = facultyWorkloads(data);
        const rows: { ref: Ref; value: object }[] = [];
        for (const k of Object.keys(fields) as Kind[]) {
            if (["footnote", "lint", "violation", "workload", "effective_preferences", "effective_anti_conflict"].includes(k))
                continue;
            if (k === "section_conflict" || k === "diagnostic") {
                for (const {key,value} of data.keyed(k,k === "section_conflict")) rows.push({ref:{kind:k,key},value});
                continue;
            }
            const items = data.values(k);
            if (!items.length && k !== "preferences" && k !== "anti_conflict") items.push(...data.values(k, true));
            items.forEach((value) => {
                const ref: Ref = (inputKinds as readonly string[]).includes(k)
                    ? refOf<InputKind>(k as InputKind, value as Records[InputKind])
                    : ({
                          kind: k,
                          key:
                              k === "prepared_join" && "id" in value ? value.id :
                              k === "prepared_meeting" && "code" in value
                                  ? value.code
                                  : k === "assignment" && "section" in value
                                    ? value.section
                                    : "0",
                      } as Ref);
                rows.push({ ref, value });
            });
        }
        const prepared = new Set(data.values("prepared_meeting", true).map((m) => m.code));
        const score = data.values("placement_score", true)[0];
        const absent = new Set(score?.unplaced);
        if (score)
            for (const value of data.values("assignment")) {
                if (prepared.has(value.section) && !absent.has(value.section))
                    rows.push({ ref: { kind: "effective_assignment", key: value.section }, value });
            }
        for (const value of workloads.values()) rows.push({ ref: { kind: "workload", key: value.faculty }, value });
        for (const value of collectLints(data, workloads)) rows.push({ ref: { kind: "lint", key: value.key }, value });
        for (const value of data.values("preferences", true))
            rows.push({ ref: { kind: "effective_preferences", key: value.faculty }, value });
        for (const {key,value} of data.keyed("anti_conflict",true))
            rows.push({ref:{kind:"effective_anti_conflict",key},value});
        for (const value of violations) rows.push({ref:{kind:"violation",key:""},value});
        this.graph = new QueryGraph(JSON.stringify(fields), JSON.stringify(links), JSON.stringify(rows));
    }
    run(q: Expression): unknown[] {
        return JSON.parse(this.graph.query(JSON.stringify(q)));
    }
    explain(a: Ref, e: string, b: Ref): { present: boolean; sources: Ref[] } {
        return JSON.parse(this.graph.explain(JSON.stringify(a), e, JSON.stringify(b)));
    }
    close() {
        this.graph.free();
    }
}

export type Batch = Record<string, Query<Kind, unknown> | Expression>;
export type Results<B extends Batch> = { [P in keyof B]: B[P] extends Query<Kind, infer R> ? R[] : unknown[] };
