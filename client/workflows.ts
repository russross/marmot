import { from, type Selection } from "./query";
import type { PolicyChange, PolicyScope } from "./policy";

export const workflows = {
    department: (name: string) => from("department", name).via("sections"),
    faculty: (name: string) => from("faculty", name).via("teaches"),
    program: (name: string) => from("program", name).via("sections"),
    teachingNeighborhood: (name: string) => from("faculty", name).via("teaches").via("programs").via("sections"),
};
export function timetable(sections: Selection<"section">) {
    const memberships = sections.via("memberships");
    const meetings = memberships.via("physical");
    return {
        listings: sections.selectAll().include("instructors", "name"),
        memberships: memberships.selectAll(),
        meetings: meetings.selectAll().include("effectiveAssignment", "slot", "room"),
        domains: meetings.via("prepared").selectAll(),
    };
}
export const actionGroups = {
    SectionScheduling: ["SectionRoster", "SectionDelivery", "SectionTimeOptions", "SectionRoomOptions"],
    ProgramAdvising: ["ProgramRequirements", "ConflictPriority"],
} as const;
export function grantGroup(
    name: string,
    grantee: string,
    group: keyof typeof actionGroups,
    scope: PolicyScope,
): PolicyChange[] {
    return actionGroups[group].map((action) => ({
        kind: "issueGrant",
        name: name + "/" + action,
        grantee,
        action,
        scope,
    }));
}
