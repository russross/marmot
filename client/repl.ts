import { clearLine, createInterface, cursorTo } from "node:readline";
import { connect, inputLabel, kinds, scopeLabel, type Kind, type Scope, type Session, type Summary } from "./index";

import { describeInput, editHelp, runEdit } from "./repl-edits";

const helpTopics: Record<string, string> = {
    show: `show KIND [filter ...] · Inspect rows and direct links. Kinds: ${kinds.join(", ")}.`,
    scope: "scope [college | department NAME | program NAME | faculty NAME] · Select a scope.",
    scopes: "scopes [filter ...] · List available scopes.",
    summary: "summary · Show the loaded term and counts.",
    ...editHelp,
    help: "help [COMMAND | TYPE] · Show command or input help. COMMAND -h also works.",
    quit: "quit · Close the client.",
};

function printHelp(topic?: string, type?: string): void {
    if (!topic) {
        console.log(Object.values(helpTopics).join("\n"));
        return;
    }
    const topicHelp = Object.hasOwn(helpTopics, topic) ? helpTopics[topic] : describeInput(topic);
    if (!topicHelp) throw new Error(`Unknown help topic ${topic}.`);
    console.log(topicHelp);
    if (type) {
        const description = describeInput(type);
        if (!description) throw new Error(`Unknown input type ${type}.`);
        console.log(description);
    }
}

const levelByName = new Set(["college", "department", "program", "faculty"]);
const aliases = new Map<string, Kind>([
    ["course", "courses"], ["section", "sections"], ["room", "rooms"], ["program", "programs"],
    ["department", "departments"], ["time", "timeslots"], ["times", "timeslots"], ["slots", "timeslots"],
    ["time-slots", "timeslots"], ["conflict", "conflicts"], ["conflict-sets", "conflicts"],
    ["assignments", "placements"], ["instructors", "faculty"],
]);
const isKind = (value: string): value is Kind => kinds.some((kind) => kind === value);

function printSummary(s: Summary): void {
    console.log(s.term ?? "No term seeded");
    console.log(`  ${s.departments} departments, ${s.programs} programs, ${s.courses} courses, ${s.sections} sections, ${s.faculty} faculty`);
    console.log(`  ${s.rooms} rooms, ${s.timeslots} time slots, ${s.diagnostics} diagnostics`);
    console.log(`  ${s.placement === "absent" ? "No placement yet" : `Active placement, ${s.unplaced ?? "unknown"} unplaced`}`);
    console.log(`  root ${s.root}`);
}

function scopeOption(scope: Scope): string {
    return scope.level === "college" ? "college" : `${scope.level} ${scopeLabel(scope)}`;
}

function words(input: string): string[] {
    // Concatenate quoted fragments in field="value with spaces" as well
    // as allowing standalone quoted keys and quoted filter phrases.
    const tokens: string[] = [];
    const pattern = /(?:[^\s"'\\]|"(?:[^"\\]|\\["\\])*"|'[^']*'|\\[\s"'\\])+/gy;
    let cursor = 0;
    while (cursor < input.length) {
        if (/\s/.test(input[cursor])) { cursor++; continue; }
        pattern.lastIndex = cursor;
        const match = pattern.exec(input);
        if (!match) throw new Error("Close the quoted phrase or escape.");
        tokens.push(match[0].replace(/"((?:[^"\\]|\\["\\])*)"|'([^']*)'|\\([\s"'\\])/g,
            (_, double, single, escaped) => double?.replace(/\\(["\\])/g, "$1") ?? single ?? escaped));
        cursor = pattern.lastIndex;
    }
    return tokens;
}

async function execute(session: Session, input: string): Promise<boolean> {
    const [word, ...args] = words(input);
    const command = word?.toLowerCase();
    if (command && args.some((arg) => arg === "-h" || arg === "--help")) {
        printHelp(command, Object.hasOwn(editHelp, command) ? args.find((arg) => !arg.startsWith("-") && !!describeInput(arg)) : undefined);
        return true;
    }
    if (command && await runEdit(session, command, args)) return true;
    switch (command?.toLowerCase()) {
        case undefined: return true;
        case "quit":
        case "exit": return false;
        case "help": printHelp(args[0], args[1]); break;
        case "summary": printSummary(session.summary()); break;
        case "scopes": {
            const filters = args.map((arg) => arg.toLowerCase());
            for (const scope of session.scopes()) {
                const label = scopeOption(scope);
                if (filters.every((filter) => label.toLowerCase().includes(filter))) console.log(label);
            }
            break;
        }
        case "scope": {
            const [level, ...name] = args;
            if (level) {
                const chosen = level.toLowerCase();
                if (!levelByName.has(chosen)) throw new Error("Choose college, department, program, or faculty.");
                const selection = name.join(" ").toLowerCase();
                const matches = session.scopes().filter((scope) => scope.level === chosen && (
                    scope.level === "college" ? !selection : scopeLabel(scope).toLowerCase() === selection
                        || (scope.level === "program" && scope.program.toLowerCase() === selection)));
                if (matches.length !== 1) {
                    throw new Error(matches.length ? "Several scopes match. Include the department in parentheses."
                        : "Scope unavailable. Use scopes to list names.");
                }
                session.selectScope(matches[0]);
            }
            console.log(scopeOption(session.scope));
            break;
        }
        case "show": {
            const [name = "", ...terms] = args;
            const word = name.toLowerCase();
            const kind = isKind(word) ? word : aliases.get(word);
            if (!kind) throw new Error(`Choose a kind: ${kinds.join(", ")}.`);
            const rows = session.inspect({ kind, terms });
            if (!rows.length) console.log("No matches in this scope.");
            for (const row of rows) {
                console.log(row.summary);
                for (const { label, values } of row.details) {
                    if (values.length === 1) console.log(`  ${label}: ${values[0]}`);
                    else {
                        console.log(`  ${label}`);
                        for (const value of values) console.log(`    ${value}`);
                    }
                }
                for (const { label, items } of row.related) {
                    console.log(`  ${label}`);
                    for (const item of items) console.log(`    ${item.summary}`);
                }
            }
            break;
        }
        default: throw new Error("Unknown command. Type help for commands.");
    }
    return true;
}

async function main(): Promise<void> {
    if (process.argv[2] === "-h" || process.argv[2] === "--help") {
        console.log("Usage: bun run client/repl.ts [SERVER_URL]");
        printHelp();
        return;
    }
    const endpoint = process.argv[2] ?? "http://127.0.0.1:50051";
    if (process.argv.length > 3) throw new Error("Usage: bun run repl.ts [SERVER_URL]");
    const account = process.env.MARMOT_ACCOUNT;
    const passwordFile = process.env.MARMOT_PASSWORD_FILE;
    if (Boolean(account) !== Boolean(passwordFile)) throw new Error("Set both MARMOT_ACCOUNT and MARMOT_PASSWORD_FILE.");
    const credentials = account && passwordFile ? {
        account,
        password: (await Bun.file(passwordFile).text()).replace(/[\r\n]+$/, ""),
        actingRole: process.env.MARMOT_ACTING_ROLE === "college-admin" ? "college-admin" as const : undefined,
    } : undefined;
    const session = await connect(endpoint, { credentials });
    const terminal = Boolean(process.stdin.isTTY && process.stdout.isTTY);
    const input = createInterface({ input: process.stdin, output: process.stdout, terminal, prompt: "marmot> " });
    const unsubscribe = session.subscribe((event) => {
        if (event.type === "scope" || event.type === "draft") return;
        if (terminal) {
            clearLine(process.stdout, 0);
            cursorTo(process.stdout, 0);
        }
        if (event.type === "update") {
            console.log(`Updated to ${event.summary.root} · ${event.changes.length} changed records`);
            for (const { action, record, location } of event.changes) console.log(`  ${action} ${record} · ${location}`);
        } else if (event.type === "stale") {
            for (const entry of event.entries) console.log(`Stale draft edit: ${inputLabel(entry.ref)}`
                + (entry.destinationOccupied ? " · rename destination is occupied." : " · captured before-value differs."));
        } else if (event.state.phase === "reconnecting") {
            console.log(`Reconnecting · ${event.state.message}`);
        } else if (event.state.phase === "ready") {
            console.log("Connected");
        }
        if (terminal) input.prompt(true);
    });
    printSummary(session.summary());
    if (terminal) input.prompt();
    input.on("SIGINT", () => input.close());
    try {
        for await (const line of input) {
            try {
                if (!await execute(session, line)) break;
            } catch (error) {
                console.error(error instanceof Error ? error.message : String(error));
            }
            if (terminal) input.prompt();
        }
    } finally {
        unsubscribe();
        session.close();
        input.close();
    }
}

await main().catch((error: unknown) => {
    console.error(`marmot: ${error instanceof Error ? error.message : String(error)}`);
    process.exitCode = 1;
});
