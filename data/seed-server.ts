#!/usr/bin/env bun

import { fileURLToPath } from "node:url";
import type { InputKind, InputRef, InputWrite, PlacementEdit } from "../client";
import { inputKinds, refOf } from "../client/inputs";
import type { Records } from "../client/records";

type SeedRecords = { [K in InputKind]?: Records[K][] };
interface Plan {
    records: SeedRecords;
    assignments: PlacementEdit[];
    issues: Record<string, string[]>;
}

const [option, endpoint, ...extra] = process.argv.slice(2);
if (extra.length || (option !== "--dry-run" && option !== "--apply") || (option === "--apply") !== Boolean(endpoint)) {
    throw new Error("Usage: data/seed-server --dry-run | --apply SERVER_URL");
}
if (endpoint && new URL(endpoint).hostname.replace(/\.$/, "") === "marmot.russross.com") {
    throw new Error("The shared database is authoritative. Seed only an isolated test instance.");
}
const child = Bun.spawnSync(["python3", fileURLToPath(new URL("term-plan.py", import.meta.url))], { stderr: "inherit" });
if (child.exitCode !== 0) process.exit(child.exitCode);
const plan = JSON.parse(child.stdout.toString()) as Plan;
if (option === "--dry-run") {
    console.log(JSON.stringify(plan, null, 2));
    process.exit(0);
}

const account = process.env.MARMOT_ACCOUNT;
const passwordFile = process.env.MARMOT_PASSWORD_FILE;
if (!account || !passwordFile || !endpoint) throw new Error("Set MARMOT_ACCOUNT and MARMOT_PASSWORD_FILE.");
const { connect } = await import("../client");
const session = await connect(endpoint, { credentials: {
    account, password: (await Bun.file(passwordFile).text()).replace(/[\r\n]+$/, ""), actingRole: "college-admin",
} });

async function write<K extends InputKind>(kind: K, row: Records[K]): Promise<void> {
    const ref: InputRef = refOf<InputKind>(kind, row);
    const identity = kind === "course" || kind === "section" || kind === "meeting" || kind === "section_meeting" ? ["code"]
        : kind === "preferences" || kind === "availability" ? ["faculty"]
        : kind === "anti_conflict" ? ["section"]
        : kind === "conflict_group" || kind === "student_group" ? ["department", "program", "name"] : ["name"];
    const fields = Object.fromEntries(Object.entries(row).filter(([key]) => !identity.includes(key)));
    const action = session.readInput(ref) ? "edit" : "add";
    try {
        await session.editInput({ action, ref, fields } as InputWrite);
    } catch (error) {
        throw new Error(`${kind} ${ref.key}: ${String(error)}`, { cause: error });
    }
}

try {
    if (session.summary().term !== "Fall 2027") throw new Error("The destination term must be Fall 2027.");
    session.begin();
    for (const kind of inputKinds) {
        for (const row of plan.records[kind] ?? []) await write(kind, row);
    }
    await session.commit();

    if (plan.assignments.length) {
        const placement = session.reviewPlacement(plan.assignments, session.summary().placement === "absent");
        if (placement.decision.status !== "accepted") {
            throw new Error(`Placement review: ${JSON.stringify(placement.decision)}`);
        }
        session.stagePlacement(placement);
        await session.commit();
    }
    console.log(JSON.stringify({ root: session.summary().root, issues: plan.issues }, null, 2));
} finally {
    session.close();
}
