// Check against the actual API with the client type checker.
import { from, type Session, type Ref } from "../client";

export function example({ live }: Session) {
    const taught = from("faculty", "Jeff").via("teaches");
    const related = taught.via("programs").via("sections");
    const computing = from("department", "Computing").via("sections");
    const sections = related.intersect(computing);
    const roster = sections.select("code", "unscheduled").include("instructors", "name").include("offering", "title");
    const first = live.query(roster).rows[0];
    const title: string | undefined = first?.offering[0]?.fields.title;
    const teacher: Ref<"faculty"> | undefined = first?.instructors[0]?.ref;
    const meetings = sections.via("memberships").via("physical");
    const rooms = meetings.via("prepared").via("eligibleRooms").select("capacity");
    return { title, teacher, rooms };
}

function rejected(live: Session) {
    const sections = from("section");
    // @ts-expect-error A course is not a section.
    sections.intersect(from("course"));
    // @ts-expect-error A raw meeting has no effective room domain.
    from("meeting").via("eligibleRooms");
    // @ts-expect-error A section has no capacity field.
    sections.select("capacity");
    // @ts-expect-error Instructors are faculty.
    sections.select("code").include("instructors", "title");
    // @ts-expect-error Unscheduled is boolean.
    sections.eq("unscheduled", "false");
    // @ts-expect-error A reference-only query exposes no fields.
    live.query(sections.select()).rows[0].fields.code;
}
