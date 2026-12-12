import { rules, room_defaults } from "../data/bell.json";
import type { Records } from "./records";

type BellTags = Partial<Record<"early" | "core" | "late" | "evening", readonly string[]>>;
const roomDefaults: Readonly<Record<string, string>> = room_defaults;

export function sectionDetails(s: Records["section"], c?: Records["course"]) {
    const credits = s.credit_hours ?? (c?.minimum_credits === c?.maximum_credits ? c?.minimum_credits : null);
    const hours = s.contact_hours ?? (c?.minimum_contact_hours === c?.maximum_contact_hours ? c?.minimum_contact_hours : null);
    const workload = s.workload_credits ?? c?.workload_credits;
    const schedule = s.schedule_type ?? c?.schedule_type;
    const classification = s.enrollment_classification ?? c?.enrollment_classification;
    const delivery = s.delivery_method ?? (c?.delivery_method === "in_person_and_online" ? null : c?.delivery_method);
    const half = /-\d+[AB]$/.test(s.supplemental_for ?? s.code);
    const weekly = s.supplemental_for ? s.contact_hours ?? 1 : hours;
    const kind = s.supplemental_for ? "si" : schedule === "lab_no_credit" && weekly !== 1 ? "lab_with_credit" : schedule;
    const rule = rules.find(r => r.schedule_type === kind && r.contact_hours === weekly
        && (r.course == null || r.course === s.course)
        && (r.credits == null || r.credits === credits)
        && (r.classification == null || r.classification === classification));
    const minutes = weekly == null ? null : (rule?.minutes ?? weekly * 50) * (half ? 2 : 1);
    const tags: BellTags = half || delivery === "online" || s.primary_section || /-\d+H$/.test(s.code) ? {} : rule?.tags ?? {};
    const core = tags.core ?? [];
    const roomTag = s.rooms.length === 1 && !s.room_tags.length ? roomDefaults[s.rooms[0]] : undefined;
    const defaultCore = core.length === 1 ? core[0] : core.find(tag => tag === roomTag) ?? core.find(tag => tag === rule?.default_core);
    return { credits, hours, workload, schedule, classification, delivery, minutes, tags, defaultCore };
}
