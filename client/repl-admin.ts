import type { PolicyChange, PolicyReview, PolicyScope, Session } from "./engine";
import { groups, integer, requireEnd } from "./repl-edits";

export const adminHelp = {
    submissions: "submissions · Show department closures, term closure and submission history.",
    whoami: "whoami · Show the signed-in account, role and connection.",
    allows: "allows ACTION RESOURCE · Check current authority on a resource key.",
    password: "password set ACCOUNT FILE | password clear ACCOUNT · Stage one password change.",
    policy: `policy CHANGE [-- CHANGE ...] · Review and stage a policy transaction.
  access NAME DEPARTMENT ACCOUNT chair|peerEdits|ownPreferences on|off
  close|open [DEPARTMENT [NOTE]] · Omit the department for the whole term.
  admin ACCOUNT on|off [create]
  protect COUNT [placement-only]
  grant NAME GRANTEE ACTION SCOPE [delegable] [parent=NAME]
  restrict NAME ACTOR ACTION SCOPE
  revoke NAME | unrestrict NAME
  SCOPE is term, department=NAME or resource=KEY [within=DEPARTMENT].`,
};

function enabled(value: string): boolean {
    if (value === "on" || value === "off") return value === "on";
    throw new Error("Choose on or off.");
}

function change(args: string[]): PolicyChange {
    const [kind, a, b, c, d, e] = args;
    if (args.some(arg => !arg.trim())) throw new Error(adminHelp.policy);
    switch (kind) {
        case "access":
            if (args.length === 6 && (d === "chair" || d === "peerEdits" || d === "ownPreferences")) {
                return { kind: "departmentAccess", name: a, department: b, account: c, access: d, enabled: enabled(e) };
            }
            break;
        case "close": case "open":
            if (!c) return { kind: "closure", department: a, closed: kind === "close", note: b };
            break;
        case "admin":
            if (b && !d && (!c || (b === "on" && c === "create"))) {
                return { kind: "collegeRole", account: a, granted: enabled(b), createAccount: !!c };
            }
            break;
        case "protect":
            if (a && !c && (!b || b === "placement-only")) {
                return { kind: "protectedScorePrefix", count: integer(a), placementOnly: !!b };
            }
            break;
        case "revoke": case "unrestrict":
            if (a && !b) return { kind: kind === "revoke" ? "revokeGrant" : "removeRestriction", name: a };
            break;
        case "grant": case "restrict": {
            if (!d) break;
            let scope: PolicyScope;
            if (d === "term") scope = { kind: "term" };
            else if (/^department=.+/.test(d)) scope = { kind: "department", department: d.slice(11) };
            else if (/^resource=.+/.test(d)) scope = { kind: "resource", resource: d.slice(9) };
            else break;
            let parent: string | undefined;
            let delegable = false;
            for (const option of args.slice(5)) {
                if (scope.kind === "resource" && !scope.withinDepartment && /^within=.+/.test(option)) {
                    scope = { ...scope, withinDepartment: option.slice(7) };
                } else if (kind === "grant" && !parent && /^parent=.+/.test(option)) parent = option.slice(7);
                else if (kind === "grant" && !delegable && option === "delegable") delegable = true;
                else throw new Error(adminHelp.policy);
            }
            return kind === "grant"
                ? { kind: "issueGrant", name: a, grantee: b, action: c, scope, parent, delegable }
                : { kind: "imposeRestriction", name: a, actor: b, action: c, scope };
        }
    }
    throw new Error(adminHelp.policy);
}

type Pending = { kind: "policy"; review: PolicyReview } | { kind: "password"; account: string; password: string | null };

// Policy and password RPCs cannot participate in a scheduling commit.
export class Administration {
    private pending?: Pending;

    constructor(private readonly session: Session) {}

    get active(): boolean { return !!this.pending; }

    async run(command: string, args: string[]): Promise<boolean> {
        const session = this.session;
        if (command === "submissions") {
            requireEnd(args);
            const policy = session.policy();
            console.log(JSON.stringify({ closed: policy?.closed_departments, term: policy?.term_closed, history: session.submissionHistory() }, null, 2));
            return true;
        }
        if (command === "whoami") {
            requireEnd(args);
            console.log(session.account ?? "Anonymous", session.actingRole ?? "", session.connection.phase);
            return true;
        }
        if (command === "allows") {
            if (args.length !== 2) throw new Error(adminHelp.allows);
            console.log(session.allowsAction(args[0], args[1]) ? "Allowed." : "Denied.");
            return true;
        }
        if (command === "policy" || command === "password") {
            const draft = session.preview();
            if (this.pending || draft && (draft.entries.length || draft.placements.length || draft.initializesPlacement)) {
                throw new Error("Commit or roll back the current transaction first.");
            }
            if (command === "policy") {
                const edits = groups(args).map(change);
                this.pending = { kind: "policy", review: await session.reviewPolicy(edits) };
                console.log(JSON.stringify(this.pending.review, null, 2));
            } else {
                const [mode, account, path] = args;
                if (!account || !(mode === "set" && path && args.length === 3 || mode === "clear" && args.length === 2)) {
                    throw new Error(adminHelp.password);
                }
                const password = mode === "set" ? (await Bun.file(path).text()).replace(/[\r\n]+$/, "") : null;
                if (password === "") throw new Error("Empty password file. Use password clear to disable sign-in.");
                this.pending = { kind: "password", account, password };
            }
            console.log("Staged. Use review, commit or rollback.");
            return true;
        }
        const pending = this.pending;
        if (!pending) return false;
        if (command === "review" || (command === "commit" && args[0] === "preview")) {
            requireEnd(command === "review" ? args : args.slice(1));
            if (pending.kind === "policy") console.log(JSON.stringify(pending.review, null, 2));
            else console.log(pending.password === null ? "Clear password for" : "Set password for", pending.account);
            return true;
        }
        if (command === "commit" || command === "rollback") {
            requireEnd(args);
            if (command === "commit") {
                if (pending.kind === "policy") await session.applyPolicy(pending.review);
                else await session.setPassword(pending.account, pending.password);
            }
            this.pending = undefined;
            if (session.preview()) session.rollback();
            console.log(command === "commit" ? "Saved." : "Transaction discarded.");
            return true;
        }
        if (!["input", "summary", "scope", "scopes", "show", "lints", "help", "watch", "unwatch", "workers", "cancel"].includes(command)) {
            throw new Error("Commit or roll back the pending " + pending.kind + " transaction first.");
        }
        return false;
    }
}
