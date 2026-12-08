import type { Scope } from "./inspection";
import { inputLabel, refOf, type InputRef, type InputValue } from "./inputs";

/** Provisional scope rules for input views and editing, before authorization. */
type Lookup = (ref: InputRef) => InputValue | undefined;

function canEdit(scope: Scope, lookup: Lookup, ref: InputRef, value?: InputValue): boolean {
    if (scope.level === "college") return true;
    if (scope.level === "program") {
        return ref.kind === "conflict_group" && ref.department === scope.department && ref.program === scope.program;
    }
    if (scope.level === "faculty") {
        // Faculty-owned input is distinct from the sections and courses
        // displayed as teaching context in the inspection view.
        return ref.key === scope.faculty && ["faculty", "availability", "preferences"].includes(ref.kind);
    }

    const department = scope.department;
    if (ref.kind === "conflict_group") return ref.department === department;
    if (ref.kind === "availability" || ref.kind === "preferences" || ref.kind === "anti_conflict") {
        const owner = lookup({ kind: ref.kind === "anti_conflict" ? "section" : "faculty", key: ref.key });
        return (owner?.kind === "faculty" || owner?.kind === "section") && owner.value.department === department;
    }
    return !!value && ["course", "section", "faculty", "program"].includes(value.kind)
        && "department" in value.value && value.value.department === department;
}

export function requireEdit(scope: Scope, lookup: Lookup, ref: InputRef, before?: InputValue, after?: InputValue): void {
    if ((before && !canEdit(scope, lookup, ref, before))
        || (after && !canEdit(scope, lookup, refOf(after.kind, after.value), after))
        || (!before && !after && !canEdit(scope, lookup, ref))) {
        throw new Error(`${inputLabel(ref)} is outside the editable scope.`);
    }
}
