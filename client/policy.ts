// Administration commands carry scheduling intent. The server expands the
// presets, evaluates current Cedar policy and publishes the resulting state.
export type PolicyScope =
    | { readonly kind: "program"; readonly name: string; readonly subject?: string; readonly withinDepartment?: string }
    | { readonly kind: "term" }
    | { readonly kind: "department"; readonly department: string }
    | { readonly kind: "resource"; readonly resource: string; readonly withinDepartment?: string };

export interface RoleConfiguration {
    readonly groups: readonly { readonly name: string; readonly accounts: readonly string[] }[];
    readonly roles: readonly { readonly name: string; readonly actions: readonly string[] }[];
    readonly assignments: readonly ({
        readonly name: string;
        readonly role: string;
        readonly scope: PolicyScope;
    } & ({ readonly account: string; readonly group?: never } | { readonly group: string; readonly account?: never }))[];
}

export type PolicyChange =
    | { readonly kind: "setRoleConfiguration"; readonly configuration: RoleConfiguration }
    | { readonly kind: "installCustomPolicy"; readonly name: string; readonly source: string }
    | { readonly kind: "removeCustomPolicy"; readonly name: string }
    | {
          readonly kind: "departmentAccess";
          readonly name: string;
          readonly department: string;
          readonly account: string;
          readonly access: "chair" | "peerEdits" | "ownPreferences";
          readonly enabled: boolean;
          readonly source?: string;
      }
    | { readonly kind: "closure"; readonly department?: string; readonly closed: boolean; readonly note?: string }
    | {
          readonly kind: "collegeRole";
          readonly account: string;
          readonly granted: boolean;
          readonly createAccount?: boolean;
      }
    | { readonly kind: "protectedScorePrefix"; readonly count: number; readonly placementOnly?: boolean }
    | {
          readonly kind: "issueGrant";
          readonly name: string;
          readonly grantee: string;
          readonly action: string;
          readonly scope: PolicyScope;
          readonly parent?: string;
          readonly delegable?: boolean;
      }
    | { readonly kind: "revokeGrant"; readonly name: string }
    | {
          readonly kind: "imposeRestriction";
          readonly name: string;
          readonly actor: string;
          readonly action: string;
          readonly scope: PolicyScope;
      }
    | { readonly kind: "removeRestriction"; readonly name: string };

export interface SubmissionEvent {
    readonly department: string;
    readonly actor: string;
    readonly at: string;
    readonly closed: boolean;
    readonly note: string | null;
}

export interface PolicyState {
    readonly roles: (Pick<RoleConfiguration, "groups" | "roles"> & {
        readonly assignments: readonly {
            readonly name: string;
            readonly role: string;
            readonly account: string | null;
            readonly group: string | null;
            readonly scope: PolicyState["grants"][number]["scope"];
            readonly issuer: string;
        }[];
    }) | null;
    readonly custom_policies: readonly { readonly name: string; readonly source: string; readonly author: string }[];
    readonly college_administrators: readonly string[];
    readonly password_self_service: readonly string[];
    readonly grants: readonly {
        readonly name: string;
        readonly grantee: string;
        readonly issuer: string;
        readonly parent: string | null;
        readonly action: string;
        readonly delegable: boolean;
        readonly scope: {
            readonly target:
                | { program: { name: string; subject: string | null } }
                | { term: object }
                | { department: string }
                | { record: string };
            readonly within_department: string | null;
        };
    }[];
    readonly restrictions: readonly {
        readonly name: string;
        readonly actor: string;
        readonly action: string;
        readonly scope: PolicyState["grants"][number]["scope"];
    }[];
    readonly closed_departments: readonly string[];
    readonly term_closed: boolean;
    readonly protected_score_prefix: number;
    readonly protect_placement_only: boolean;
}

type ReviewedGrant = PolicyState["grants"][number];

export interface Revocation {
    readonly removed: ReviewedGrant;
    /** Removed ancestors, starting at the immediate issuer's grant. */
    readonly sources: readonly string[];
    /** Other grants for this recipient and action, with their own scopes. */
    readonly remaining: readonly ReviewedGrant[];
}

function sameGrant(a: ReviewedGrant, b: ReviewedGrant): boolean {
    if (a.action !== b.action || a.delegable !== b.delegable || a.grantee !== b.grantee ||
        a.issuer !== b.issuer || a.parent !== b.parent || a.scope.within_department !== b.scope.within_department) return false;
    const x = a.scope.target, y = b.scope.target;
    if ("term" in x) return "term" in y;
    if ("department" in x) return "department" in y && x.department === y.department;
    if ("record" in x) return "record" in y && x.record === y.record;
    return "program" in y && x.program.name === y.program.name && x.program.subject === y.program.subject;
}

export function revocations(before: PolicyState, after: PolicyState): Revocation[] {
    const current = new Map(after.grants.map(g => [g.name, g]));
    const removed = new Map<string, ReviewedGrant>();
    for (const grant of before.grants) {
        const replacement = current.get(grant.name);
        if (!replacement || !sameGrant(grant, replacement)) removed.set(grant.name, grant);
    }
    return [...removed.values()].map(grant => {
        const sources: string[] = [];
        for (let parent = grant.parent; parent && removed.has(parent); parent = removed.get(parent)?.parent ?? null) {
            if (sources.includes(parent)) throw Error("Cyclic grant provenance");
            sources.push(parent);
        }
        const remaining = after.grants.filter(g => g.grantee === grant.grantee && g.action === grant.action);
        return { removed: grant, sources, remaining };
    });
}

export interface PolicyReview {
    readonly root: string;
    readonly changes: readonly PolicyChange[];
    readonly result: PolicyState;
    readonly revocations: readonly Revocation[];
}

function encodeScope(scope: PolicyScope): object {
    switch (scope.kind) {
        case "program":
            return {
                target: { program: { name: scope.name, subject: scope.subject } },
                within_department: scope.withinDepartment,
            };
        case "term":
            return { target: { term: {} } };
        case "department":
            return { target: { department: scope.department } };
        case "resource":
            return { target: { record: scope.resource }, within_department: scope.withinDepartment };
    }
}

export function encodePolicyChanges(changes: readonly PolicyChange[]): string {
    const access = { chair: 1, peerEdits: 2, ownPreferences: 3 } as const;
    return JSON.stringify(
        changes.map((edit) => {
            let change: object;
            switch (edit.kind) {
                case "setRoleConfiguration":
                    change = {
                        set_role_configuration: {
                            ...edit.configuration,
                            assignments: edit.configuration.assignments.map(assignment => ({
                                ...assignment,
                                scope: encodeScope(assignment.scope),
                                issuer: "",
                            })),
                        },
                    };
                    break;
                case "installCustomPolicy":
                    change = { install_custom_policy: { name: edit.name, source: edit.source, author: "" } };
                    break;
                case "removeCustomPolicy":
                    change = { remove_custom_policy: edit.name };
                    break;
                case "departmentAccess":
                    change = {
                        set_department_access: {
                            name: edit.name,
                            department: edit.department,
                            account: edit.account,
                            kind: access[edit.access],
                            enabled: edit.enabled,
                            source: edit.source,
                        },
                    };
                    break;
                case "closure":
                    change = { set_closure: { department: edit.department, closed: edit.closed, note: edit.note } };
                    break;
                case "collegeRole":
                    change = {
                        set_college_role: {
                            account: edit.account,
                            granted: edit.granted,
                            create_account: edit.createAccount ?? false,
                        },
                    };
                    break;
                case "protectedScorePrefix":
                    change = {
                        set_score_protection: { prefix: edit.count, placement_only: edit.placementOnly ?? false },
                    };
                    break;
                case "issueGrant":
                    change = {
                        issue_grant: {
                            name: edit.name,
                            grantee: edit.grantee,
                            issuer: "",
                            action: edit.action,
                            scope: encodeScope(edit.scope),
                            parent: edit.parent,
                            delegable: edit.delegable ?? false,
                        },
                    };
                    break;
                case "revokeGrant":
                    change = { revoke_grant: edit.name };
                    break;
                case "imposeRestriction":
                    change = {
                        impose_restriction: {
                            name: edit.name,
                            actor: edit.actor,
                            action: edit.action,
                            scope: encodeScope(edit.scope),
                        },
                    };
                    break;
                case "removeRestriction":
                    change = { remove_restriction: edit.name };
                    break;
            }
            return { change };
        }),
    );
}
