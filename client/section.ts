import { rules, room_defaults } from "../data/bell.json";
import type { InputPatch, InputWrite } from "./inputs";
import type { Records } from "./records";

type BellTags = Partial<Record<"early" | "core" | "late" | "evening", readonly string[]>>;
const roomDefaults: Readonly<Record<string, string>> = room_defaults;

export function meetingOwner(code: string): string {
    return code.replace(/\.\d+$/, "");
}

export function memberships(links: Records["section_meeting"][]) {
    const groups = new Map<string, typeof links>();
    for (const link of links) {
        const owner = meetingOwner(link.code);
        const group = groups.get(owner) ?? [];
        group.push(link);
        groups.set(owner, group);
    }
    return groups;
}

export function addMeeting(code: string, fields: InputPatch<"meeting"> = {}, participation: InputPatch<"section_meeting"> = {}): InputWrite[] {
    return [
        { action: "add", ref: { kind: "meeting", key: code }, fields },
        { action: "add", ref: { kind: "section_meeting", key: code }, fields: { ...participation, meeting: code } },
    ];
}

export function addSection(code: string, fields: InputPatch<"section">, first: InputPatch<"meeting"> = {}): InputWrite[] {
    const listing: InputWrite = { action: "add", ref: { kind: "section", key: code }, fields };
    return fields.unscheduled ? [listing] : [listing, ...addMeeting(code + ".1", first)];
}

export function supplementalInstruction(code: string, fields: InputPatch<"meeting"> = {}): InputWrite[] {
    return addMeeting(code, { ...fields, schedule_type: "si", contact_hours: 1 },
        { attending_faculty: { names: [] }, counts_toward_contact: false, reason: "Supplemental instruction" });
}

export function shareMeeting(code: string, meeting: string, reason: string, faculty?: string[]): InputWrite {
    return {action:"add", ref:{kind:"section_meeting", key:code}, fields:{
        meeting, reason, attending_faculty: faculty ? {names:faculty} : null,
    }};
}

/** Bind existing independent components. Keep the individual requirements intact. */
export function joinMeetings(
    codes: readonly string[],
    options: { manager?: string; reason: string; crossListed?: boolean; relation?: "exact" | "contains" },
): InputWrite[] {
    if (new Set(codes).size !== codes.length || codes.length < 2 || !options.reason.trim()) {
        throw Error("A join requires distinct meetings and a reason");
    }
    const contained = options.relation === "contains";
    if (contained && (codes.length !== 2 || options.crossListed)) throw Error("Containment requires two components without cross-listing");
    const [activity, ...members] = codes;
    const writes: InputWrite[] = [{action:"edit", ref:{kind:"meeting",key:activity},
        fields:{manager:options.manager ?? null, cross_listed:options.crossListed ?? false}}];
    for (const key of members) {
        writes.push({action:"edit",ref:{kind:"section_meeting",key},fields:{meeting:activity,contained,reason:options.reason}});
    }
    return writes;
}

/** Restore independently authored components, preserving their options and IDs. */
export function dissolveMeetingJoin(codes: readonly string[]): InputWrite[] {
    if (new Set(codes).size !== codes.length || codes.length < 2) {
        throw Error("Expected distinct joined meetings");
    }
    const [activity, ...members] = codes;
    const writes: InputWrite[] = [{action:"edit",ref:{kind:"meeting",key:activity},fields:{manager:null,cross_listed:false}}];
    for (const key of members) {
        writes.push({action:"edit",ref:{kind:"section_meeting",key},fields:{meeting:key,contained:false,reason:""}});
    }
    return writes;
}

export function concurrentTeaching(code: string, other: string, faculty: string, reason: string): InputWrite {
    return {action:"edit",ref:{kind:"meeting", key:code}, fields:{
        effects:[{faculty,skip_windows:false,skip_occupancy:false,skip_preferences:true}],
        overlaps:[{faculty,other,reason}],
    }};
}

export function containedMeeting(short: string, long: string, room: string, faculty: string[], reason: string): InputWrite {
    return {action:"edit",ref:{kind:"meeting", key:short}, fields:{
        effects:faculty.map(name => ({faculty:name,skip_windows:false,skip_occupancy:false,skip_preferences:true})),
        overlaps:faculty.map(name => ({faculty:name,other:long,reason})),
        room_exceptions:[{room,other:long,reason,contained:true}],
    }};
}

export function sectionDetails(s: Records["section"], c?: Records["course"], meeting?: Records["meeting"]) {
    const component = meeting != null && (meeting.schedule_type != null || meeting.contact_hours != null);
    const credits = s.credit_hours ?? (c?.minimum_credits === c?.maximum_credits ? c?.minimum_credits : null);
    const schedule = meeting?.schedule_type ?? s.schedule_type ?? c?.schedule_type;
    const inheritedHours = c?.minimum_contact_hours === c?.maximum_contact_hours ? c?.minimum_contact_hours : null;
    const hours = component ? meeting.contact_hours ?? (schedule === "si" ? 1 : null) : s.contact_hours ?? inheritedHours;
    const workload = s.workload_credits ?? c?.workload_credits;
    const classification = s.enrollment_classification ?? c?.enrollment_classification;
    const delivery = s.delivery_method ?? (c?.delivery_method === "in_person_and_online" ? null : c?.delivery_method);
    const half = /-\d+[AB]$/.test(s.code);
    const kind = schedule === "lab_no_credit" && hours !== 1 ? "lab_with_credit" : schedule;
    const rule = rules.find(r => r.schedule_type === kind && r.contact_hours === hours
        && (r.course == null || r.course === s.course)
        && (r.credits == null || r.credits === credits)
        && (r.classification == null || r.classification === classification));
    const minutes = hours == null ? null : (rule?.minutes ?? hours * 50) * (half ? 2 : 1);
    const tags: BellTags = half || delivery === "online" || /-\d+H$/.test(s.code) ? {} : rule?.tags ?? {};
    const core = tags.core ?? [];
    const roomTag = meeting?.rooms.length === 1 && !meeting.room_tags.length ? roomDefaults[meeting.rooms[0]] : undefined;
    const defaultCore = core.length === 1 ? core[0] : core.find(tag => tag === roomTag) ?? core.find(tag => tag === rule?.default_core);
    return { credits, hours, workload, schedule, classification, delivery, minutes, tags, defaultCore };
}
