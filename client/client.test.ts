import { serve } from "./hosted";
import { connect as startClient, from, release, joinMeetings } from "./index";
import { afterAll, beforeAll, expect, test } from "bun:test";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { connect, addSection, shareMeeting, concurrentTeaching, supplementalInstruction, type Inspection, type ObservedChange, type SessionEvent } from "./engine";

import { canonical_digest, decode_session, encode_login } from "./generated/marmot_browser.js";
import { Transport } from "./transport";
const credentials = { account: "Admin", password: "initial", actingRole: "college-admin" as const };
const solverBinary = new URL("../target/debug/marmot-solve", import.meta.url).pathname;
const serverBinary = new URL("../target/debug/marmot-server", import.meta.url).pathname;
const proto = new URL("../proto/sync.proto", import.meta.url).pathname;
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
let directory: string;
let process: Bun.Subprocess | undefined;
let endpoint: string;
let port: number;

async function start(): Promise<void> {
    process = Bun.spawn([serverBinary, join(directory, "term.db"), `127.0.0.1:${port}`], {
        stdout: "ignore", stderr: "inherit", env: { ...Bun.env, MARMOT_WORKER_CREDENTIALS: directory },
    });
    for (let i = 0; i < 50; i++) {
        try {
            const connection = await Bun.connect({
                hostname: "127.0.0.1", port, socket: { data() {}, error() {} },
            });
            connection.end();
            return;
        } catch {
            if (process.exitCode !== null) throw new Error("marmot-server exited");
            await sleep(20);
        }
    }
    throw new Error("marmot-server did not start");
}

async function stop(): Promise<void> {
    if (!process) return;
    process.kill();
    await process.exited;
    process = undefined;
}

beforeAll(async () => {
    directory = await mkdtemp(join(tmpdir(), "marmot-client-"));
    const reservation = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: () => new Response() });
    port = reservation.port!;
    endpoint = `http://127.0.0.1:${port}`;
    await reservation.stop(true);
    const boot = Bun.spawnSync([serverBinary, "bootstrap", join(directory, "term.db"),
        "Test Term", "2027-08-23", "2027-12-10", credentials.account],
    { stdin: Buffer.from(credentials.password + "\n") });
    if (boot.exitCode) throw new Error(boot.stderr.toString());
    await start();
});
afterAll(async () => {
    await stop();
    if (directory) await rm(directory, { force: true, recursive: true });
});

async function commit(id: string, changes: string): Promise<void> {
    const encoded = Bun.spawnSync(["protoc", "--encode=marmot.sync.v1.CommitRequest",
        `--proto_path=${new URL("../proto/", import.meta.url).pathname}`, proto], {
        stdin: Buffer.from(`operation_id: "${id}" term: "Test Term" ${changes}`),
    });
    if (encoded.exitCode) throw new Error(encoded.stderr.toString());
    const transport = new Transport(endpoint, new AbortController().signal);
    const token = decode_session(await transport.call("Login", encode_login(credentials.account, credentials.password)));
    transport.authorize(token, credentials.actingRole);
    await transport.call("Commit", encoded.stdout);
}

async function until(predicate: () => boolean): Promise<void> {
    for (let i = 0; i < 150; i++) {
        if (predicate()) return;
        await sleep(20);
    }
    throw new Error("Expected client update did not arrive");
}

test("remembered sign-in survives restart and logout revokes only the matching session", async () => {
    const saved = new Map<string, string>();
    const remember = {
        getItem: (key: string) => saved.get(key) ?? null,
        setItem: (key: string, value: string) => { saved.set(key, value); },
        removeItem: (key: string) => { saved.delete(key); },
    };
    saved.set("marmot.login:" + endpoint, "malformed");
    const anonymous = await connect(endpoint, { remember });
    expect(anonymous.account).toBeNull();
    expect(saved.size).toBe(0);
    anonymous.close();
    const first = await connect(endpoint, { credentials, remember });
    first.close();
    expect(saved.size).toBe(1);
    const [[key, oldToken]] = saved;
    expect(oldToken).not.toContain(credentials.password);
    await stop();
    await expect(connect(endpoint, { remember })).rejects.toThrow();
    expect(saved.get(key)).toBe(oldToken);
    await start();
    const guest = await connect(endpoint);
    expect(guest.account).toBeNull();
    guest.close();
    const resumed = await connect(endpoint + "/", { remember });
    expect(resumed.account).toBe(credentials.account);
    expect(resumed.actingRole).toBe("college-admin");
    expect(resumed.allowsAction("Calendar", "term")).toBe(true);
    expect(saved.get(key)).toBe(oldToken);
    const other = await connect(endpoint, { credentials, remember });
    const newerToken = saved.get(key)!;
    expect(newerToken).not.toBe(oldToken);
    other.close();
    await resumed.logout();
    expect(resumed.connection.phase).toBe("closed");
    expect(saved.get(key)).toBe(newerToken);
    saved.set(key, oldToken);
    const revoked = await connect(endpoint, { remember });
    expect(revoked.account).toBeNull();
    expect(revoked.allowsAction("Calendar", "term")).toBe(false);
    expect(saved.size).toBe(0);
    revoked.close();
    saved.set(key, newerToken);
    const latest = await connect(endpoint, { remember });
    expect(latest.account).toBe(credentials.account);
    await latest.logout();
    expect(saved.size).toBe(0);
});

test("flat snapshot paths keep natural keys stable across department changes", async () => {
    const client = await connect(endpoint, { credentials });
    const changes: ObservedChange[] = [];
    client.subscribe(event => {
        if (event.type === "update") changes.push(...event.changes);
    });
    try {
        const program = { kind: "program", key: "Art/Design" } as const;
        const a = { kind: "department", key: "Arts" } as const;
        const b = { kind: "department", key: "Design" } as const;
        client.begin();
        for (const ref of [a, b]) await client.editInput({ action: "add", ref, fields: {} });
        await client.editInput({ action: "add", ref: program, fields: { department: a.key } });
        await client.commit();
        const scope = { level: "program", department: a.key, program: program.key } as const;
        client.selectScope(scope);
        const views: (readonly Inspection[])[] = [];
        const unsubscribe = client.watchInspection({ kind: "programs" }, rows => views.push(rows));
        expect(views[0]).toHaveLength(1);
        changes.length = 0;
        await client.editInput({ action: "edit", ref: program, fields: { department: b.key } });
        expect(changes.filter(change => change.location.includes(program.key))).toEqual([
            { action: "changed", record: "program", location: "program / Art/Design" },
        ]);
        expect(client.scope).toEqual(scope);
        expect(client.inspect({ kind: "term" })).toEqual([]);
        expect(client.inputs("program")).toEqual([]);
        expect(views[1]).toEqual([]);
        expect(() => client.selectScope(scope)).toThrow("unavailable");
        unsubscribe();
        client.selectScope({ level: "college" });
        expect(views).toHaveLength(2);
        client.begin();
        for (const ref of [program, a, b]) await client.editInput({ action: "delete", ref });
        await client.commit();
        expect(client.readInput(program)).toBeUndefined();
    } finally { client.close(); }
});

test("verified synchronization, scoped views, and optimistic input drafts", async () => {
    const client = await connect(endpoint, { credentials });
    try {
        expect(client.summary().term).toBe("Test Term");
        expect(client.allowsAction("Calendar", "term")).toBe(true);
        const events: SessionEvent[] = [];
        client.subscribe((event) => events.push(event));
        await commit("seed", `
            changes { after { department { name: "Computing" } } }
            changes { after { department { name: "Science" } } }
            changes { after { program { name: "Computing major" department: "Computing" } } }
            changes { after { faculty { name: "Ross Example" department: "Computing" releases { description: "Chair" credits: 3 } } } }
            changes { after { availability { faculty: "Ross Example" windows { days: 1 start: 540 end: 600 } } } }
            changes { after { course { code: "CS 2810" department: "Computing" title: "Systems" } } }
            changes { after { course { code: "BIOL 1000" department: "Science" title: "Biology" } } }
            changes { after { meeting { code: "CS 2810-01.1" } } }
            changes { after { section_meeting { code: "CS 2810-01.1" meeting: "CS 2810-01.1" } } }
            changes { after { section { code: "CS 2810-01" course: "CS 2810" faculty: "Ross Example" } } }
            changes { after { conflict_group { department: "Computing" program: "Computing major" name: "Required courses" courses: "CS 2810" } } }
        `);
        await until(() => client.summary().departments === 2);
        expect(client.summary().placement).toBe("absent");
        expect(events.some((event) => event.type === "update" && event.changes.some((change) => change.action === "added"))).toBe(true);
        const courses = client.inspect({ kind: "courses", terms: ["cs", "2810"] });
        expect(courses).toHaveLength(1);
        expect(courses[0].related.find((group) => group.label === "Programs")?.items[0].summary).toContain("Computing major");
        expect(client.inspect({ kind: "courses", terms: ["ross"] })).toHaveLength(0);
        expect(client.workloads()[0].releases).toEqual([{ description: "Chair", credits: 3 }]);
        expect(client.score()).toBeNull();
        const groups = client.inputs("conflict_group");
        expect(groups[0].ref).toEqual({ kind: "conflict_group", key: "Required courses", department: "Computing", program: "Computing major" });
        expect(client.readInput(groups[0].ref)?.value).toEqual(groups[0].value);
        const timetableCounts: number[] = [];
        const stopTimetable = client.watchTimetable(view => timetableCounts.push(view.meetings.length));
        const courseCounts: number[] = [];
        const stopInputs = client.watchInputs("course", rows => courseCounts.push(rows.length));
        const view = client.timetable();
        expect(view.sections[0].memberships[0].meeting).toBe("CS 2810-01.1");
        expect(view.meetings[0].placement).toBeNull();
        view.meetings[0].domain.rooms.push("test");
        expect(client.timetable().meetings[0].domain.rooms).toEqual([]);
        const faculty = client.inspect({ kind: "faculty", terms: ["ross"] })[0];
        expect(faculty.details.find((item) => item.label === "Availability")?.values).toEqual(["M 09:00–10:00"]);
        expect(faculty.related[0].items[0].summary).toContain("CS 2810-01");
        expect("details" in faculty.related[0].items[0]).toBe(false);

        const originalId = client.inputs("section_meeting").find(row => row.ref.key === "CS 2810-01.1")?.value.meeting_id;
        expect(originalId).toMatch(/^[1-9][0-9]*$/);
        client.selectScope({ level: "department", department: "Science" });
        expect(client.inspect({ kind: "faculty" })).toHaveLength(0);
        expect(client.inputs("availability")).toEqual([]);
        expect(client.inputs("section_meeting")).toEqual([]);
        expect(timetableCounts).toEqual([1, 0]);
        expect(courseCounts).toEqual([2, 1]);
        stopTimetable();
        stopInputs();
        client.selectScope({ level: "program", department: "Computing", program: "Computing major" });
        expect(client.inspect({ kind: "courses" }).map(({ summary }) => summary)).toEqual(["CS 2810 · Systems (Computing)"]);
        client.selectScope({ level: "faculty", faculty: "Ross Example" });
        expect(client.inspect({ kind: "sections" })).toHaveLength(1);

        expect(client.inputs("section_meeting")[0].ref.key).toBe("CS 2810-01.1");
        expect(timetableCounts).toEqual([1, 0]);
        expect(courseCounts).toEqual([2, 1]);
        const views: (readonly Inspection[])[] = [];
        const unsubscribe = client.watchInspection({ kind: "courses" }, (rows) => views.push(rows));
        expect(views).toHaveLength(1);
        await commit("rename-title", `
            changes {
                before { course { code: "CS 2810" department: "Computing" title: "Systems" } }
                after { course { code: "CS 2810" department: "Computing" title: "Computer Systems" } }
            }
        `);
        await until(() => views.length === 2);
        expect(views[1][0].summary).toContain("Computer Systems");
        expect(views[1][0].key).toEqual(views[0][0].key);

        await stop();
        await until(() => client.connection.phase === "reconnecting");
        expect(client.inspect({ kind: "sections" })).toHaveLength(1);
        await start();
        await commit("delete", `
            changes { before { meeting { code: "CS 2810-01.1" } } }
            changes { before { section_meeting { meeting_id: "${originalId}" code: "CS 2810-01.1" meeting: "CS 2810-01.1" } } }
            changes { before {
                section { code: "CS 2810-01" course: "CS 2810" faculty: "Ross Example" }
            } }
        `);
        await until(() => client.connection.phase === "ready" && views.length === 3);
        expect(views[2]).toEqual([]);
        expect(events.some((event) => event.type === "update" && event.changes.some((change) => change.action === "removed"))).toBe(true);
        const fresh = await connect(endpoint, { credentials });
        try { expect(fresh.summary().root).toBe(client.summary().root); } finally { fresh.close(); }
        unsubscribe();

        await exerciseEdits();
    } finally {
        client.close();
    }
}, 15_000);

async function exerciseEdits(): Promise<void> {
    const editor = await connect(endpoint, { credentials });
    const peer = await connect(endpoint, { credentials });
    const events: SessionEvent[] = [];
    editor.subscribe((event) => events.push(event));
    const course = { kind: "course", key: "CS 2810" } as const;
    const room = { kind: "room", key: "Room A" } as const;
    const section = { kind: "section", key: "CS 2810-01" } as const;
    try {
        await editor.editInput({ action: "add", ref: { kind: "building", key: "Smith" }, fields: {} });
        expect((await editor.editInput({ action: "add", ref: room, fields: { capacity: 25 } })).status).toBe("saved");
        const students = { kind: "student_group", department: "Computing", program: "Computing major", key: "Required courses" } as const;
        await expect(editor.editInput({action:"add", ref:students, fields:{}})).rejects.toThrow("explicit");
        await expect(editor.editInput({action:"add", ref:students, fields:{priority:0}})).rejects.toThrow("explicit");
        await editor.editInput({action:"add", ref:students, fields:{priority:4, headcount:0, requirements:[{courses:["CS 2810","BIOL 1000"]}]}});
        editor.selectScope({level:"program",department:students.department,program:students.program});
        expect(editor.inputs("student_group")[0]).toMatchObject({ref:students,value:{priority:4,headcount:0,enabled:true,requirements:[{courses:["BIOL 1000","CS 2810"]}]}});
        expect(editor.inputs("conflict_group")).toHaveLength(1);
        editor.selectScope({level:"college"});
        await editor.editInput({action:"delete",ref:students});
        const saved = editor.summary().root;
        editor.begin();
        await editor.editInput({ action: "edit", ref: course, fields: { title: "Local title" } });
        await editor.editInput({ action: "edit", ref: room, fields: { capacity: 35 } });
        await editor.editInput({ action: "edit", ref: room, fields: { building: "Smith" } });
        expect(editor.summary().root).toBe(saved);
        expect(editor.preview()?.entries).toHaveLength(2);
        expect(editor.reviewDraft()).toEqual({ status: "accepted", score_delta: null });
        expect(editor.preview()?.entries[1].before?.value).toMatchObject({ capacity: 25 });
        expect(editor.readInput(room)?.value).toMatchObject({ capacity: 35, building: "Smith" });
        await until(() => peer.summary().root === saved);
        await peer.editInput({ action: "edit", ref: course, fields: { title: "Peer title" } });
        await until(() => events.some((event) => event.type === "stale"));
        const stale = editor.preview()?.entries[0];
        expect(stale?.before?.value).toMatchObject({ title: "Computer Systems" });
        expect(stale?.current?.value).toMatchObject({ title: "Peer title" });
        expect(stale?.stale).toBe(true);
        expect(editor.reviewDraft()).toEqual({ status: "conflict", keys: ["course/CS 2810"] });
        await expect(editor.commit()).rejects.toThrow("before-values differ");
        expect(editor.preview()?.entries).toHaveLength(2);
        expect(peer.readInput(room)?.value).toMatchObject({ capacity: 25 });
        const refreshed = await editor.refresh(course);
        expect(refreshed).toHaveLength(1);
        expect(editor.preview()?.entries[0].before?.value).toMatchObject({ title: "Peer title" });
        expect(peer.readInput(course)?.value).toMatchObject({ title: "Peer title" });
        editor.rollback(room);
        expect(editor.preview()?.entries).toHaveLength(1);
        expect((await editor.commit()).status).toBe("saved");
        expect(editor.preview()).toBeNull();
        expect(editor.readInput(course)?.value).toMatchObject({ title: "Local title" });

        // A saved input reaches the same anti-entropy reporting path when
        // Rust expands the section's available time domain.
        editor.begin();
        await editor.editInput({ action: "add", ref: { kind: "slot", key: "M0900" },
            fields: { days: 1, start: 540, duration: 50 } });
        await editor.editInputs(addSection(section.key, {course:course.key,faculty:["Ross Example"]}, {slots:["M0900"]}));
        await editor.commit();
        expect(events.some((event) => event.type === "update" && event.changes.some((change) =>
            change.record === "prepared_meeting" && change.location.startsWith("prepared_meeting /")))).toBe(true);
        expect(editor.summary().placement).toBe("absent");

        editor.begin();
        await editor.editInput({ action: "rename", ref: section, to: "CS 2810-02" });
        await editor.editInput({ action: "edit", ref: section, fields: { campus: "Main" } });
        await editor.commit();
        expect(editor.readInput(section)).toBeUndefined();
        expect(editor.readInput({ ...section, key: "CS 2810-02" })?.value).toMatchObject({ campus: "Main" });

        editor.selectScope({ level: "faculty", faculty: "Ross Example" });
        editor.begin();
        expect((await editor.editInput({ action: "edit", ref: course, fields: { title: "Outside view" } })).status).toBe("staged");
        expect(editor.reviewDraft()?.status).toBe("accepted");
        await editor.editInput({ action: "edit", ref: { kind: "availability", key: "Ross Example" },
            fields: { windows: [{ days: 3, start: 540, end: 630 }] } });
        editor.rollback();
        expect(editor.preview()).toBeNull();

        const restricted = await connect(endpoint, { credentials: { account: credentials.account, password: credentials.password } });
        try {
            restricted.begin();
            await restricted.editInput({ action: "edit", ref: room, fields: { capacity: 81 } });
            expect(restricted.reviewDraft()).toEqual({ status: "denied", action: "Room", resource: "room/Room A" });
            await expect(restricted.commit()).rejects.toThrow('Room on "room/Room A" is outside the acting authority');
        } finally { restricted.close(); }

        editor.selectScope({ level: "college" });
        const tokenPath = join(directory, "testworker");
        await writeFile(tokenPath, "a-test-worker-credential-at-least-32-bytes", { mode: 0o600 });
        const worker = Bun.spawn([solverBinary, endpoint, "testworker", "30", "256"], {
            env: { ...Bun.env, MARMOT_WORKER_TOKEN_FILE: tokenPath },
            stdout: "ignore", stderr: "inherit",
        });
        try {
            for await (const workers of editor.watchSolvers(AbortSignal.timeout(5000))) {
                if (workers.some((entry) => entry.name === "testworker" && !entry.busy)) break;
            }
            editor.begin();
            await editor.editInput({ action: "edit", ref: room, fields: { capacity: 83 } });
            const root = editor.summary().root;
            const id = await editor.startSolve({
                worker: "testworker", source: "draft", sections: ["CS 2810-02.1"],
                settings: { engine: "sat", seconds: 10, memoryBytes: 128 * 1024 * 1024 },
            });
            let terminal;
            for await (const update of editor.watchSolve(id, AbortSignal.timeout(12000))) {
                if (update.terminal) terminal = update;
            }
            expect(terminal?.phase, JSON.stringify(terminal)).toBe("complete");
            expect(terminal?.staged).toBe(true);
            expect(terminal?.candidate?.edits).toEqual([{ section: "CS 2810-02.1", slot: "M0900", room: null }]);
            expect(editor.summary().root).toBe(root);
            expect(editor.preview()?.entries).toHaveLength(1);
            expect(editor.preview()?.initializesPlacement).toBe(true);
            expect(editor.preview()?.placements[0]?.after).toMatchObject({ section: "CS 2810-02.1", slot: "M0900" });
            expect((await editor.commit()).status).toBe("saved");
            expect(editor.summary().placement).toBe("active");

            const checkImprovement = async (engine: "search" | "dfs") => {
                const root = editor.summary().root;
                const run = await editor.startSolve({
                    worker: "testworker", source: "live", sections: ["CS 2810-02.1"],
                    settings: { engine, improve: true, dfsDepth: 1, seconds: 2, memoryBytes: 128 * 1024 * 1024 },
                });
                for await (const update of editor.watchSolve(run, AbortSignal.timeout(6000))) {
                    if (!update.terminal) continue;
                    expect(update.candidate).not.toBeNull();
                    expect(update.staged).toBe(true);
                }
                expect(editor.summary().root).toBe(root);
                editor.rollback();
            };
            await checkImprovement("search");
            await checkImprovement("dfs");

            // Infeasible draft. Both rooms and rosters collide and the
            // curriculum rule independently forbids the same pair.
            const beforeCoverage = editor.summary().root;
            editor.begin();
            const teacher = "Guest Instructor";
            const pair = ["CS 2810-03", "CS 2810-04"];
            await editor.editInput({ action: "add", ref: { kind: "faculty", key: teacher }, fields: { department: "Computing" } });
            for (const key of pair) {
                await editor.editInputs(addSection(key, {course:course.key,faculty:[teacher]},
                    {slots:["M0900"],rooms:["Room A"],requires_room:true}));
            }
            await editor.editInputs(addSection("CS 2810-05", {course:course.key}, {slots:[],slot_tags:[]}));
            await editor.editInput({ action: "add", ref: { kind: "program", key: "Test degree" }, fields: { department: "Computing" } });
            await editor.editInput({ action: "add", ref: { kind: "conflict_group", department: "Computing", program: "Test degree", key: "Core" },
                fields: { priority: 0, sections: pair } });
            const fallback = await editor.startSolve({
                worker: "testworker", source: "draft", sections: [...pair, "CS 2810-05"].map(k => k+".1"),
                settings: { engine: "sat", seconds: 10, memoryBytes: 128 * 1024 * 1024 },
            });
            let result;
            for await (const status of editor.watchSolve(fallback, AbortSignal.timeout(12000))) {
                if (status.terminal) result = status;
            }
            expect(result?.phase, JSON.stringify(result)).toBe("complete");
            expect(result?.staged).toBe(true);
            expect(result?.coverage).toMatchObject({ total: 4, placed: 2, optimal: true,
                fixed_absences: [{ section: "CS 2810-05.1", reason: "No eligible time" }] });
            expect(result?.coverage?.omissions).toHaveLength(1);
            const omitted = result!.coverage!.omissions[0];
            const placed = result!.candidate!.edits[0].section;
            expect([omitted.section, placed].sort()).toEqual(pair.map(k => k+".1"));
            expect(omitted.trials).toEqual([{ options: [{ slot: "M0900", room: "Room A" }], required_matches: [],
                displaced: [{ section: placed, slot: "M0900", room: "Room A", fixed: false,
                    reasons: ["Same room: Room A", "Curriculum group Computing / Test degree / Core", "Instructor Guest Instructor"] }] }]);
            expect(editor.summary().root).toBe(beforeCoverage);
            expect(editor.reviewDraft()?.status).toBe("accepted");
            editor.rollback();
        } finally {
            worker.kill();
            await worker.exited;
        }

        const unplace = [{ section: "CS 2810-02.1", slot: null }];
        editor.stagePlacement(editor.reviewPlacement(unplace));
        await until(() => peer.summary().placement === "active");
        peer.stagePlacement(peer.reviewPlacement(unplace));
        await peer.commit();
        const refreshedPlacement = await editor.refreshPlacement();
        expect(refreshedPlacement).toHaveLength(1);
        expect(refreshedPlacement[0].stale).toBe(true);
        expect(editor.reviewDraft()).toBeNull();
        expect((await editor.commit()).status).toBe("unchanged");

        editor.stagePlacement(editor.reviewMove({section:"CS 2810-02.1",slot:"M0900"}));
        await peer.editInput({action:"edit",ref:{kind:"section_meeting",key:"CS 2810-02.1"},fields:{reason:"Verified meeting"}});
        await until(() => editor.summary().root === peer.summary().root);
        expect(editor.preview()?.placements[0].stale).toBe(true);
        await expect(editor.commit()).rejects.toThrow("before-values differ");
        expect(editor.reviewDraft()).toEqual({status:"conflict",keys:["section_meeting/CS 2810-02.1"]});
        editor.rollback();

        await editor.editInputs(addSection("CS 2810-03", {course:course.key,faculty:["Ross Example"]}, {slots:["M0900"]}));
        editor.stagePlacement(editor.reviewMove({ section: "CS 2810-02.1", slot: "M0900" }));
        await editor.commit();
        const occupiedRoot = editor.summary().root;
        const beforeMove = editor.score()!;
        expect(beforeMove.violations.some(v => v.priority === 0 && v.meetings.includes("CS 2810-03.1"))).toBe(true);
        const targets = editor.destinations("CS 2810-03.1");
        expect(targets).toHaveLength(1);
        expect(targets[0]).toMatchObject({slot:"M0900",room:null,displaced:["CS 2810-02.1"],broken_matches:[]});
        const displacement = editor.reviewMove(targets[0]);
        expect(displacement.decision.status).toBe("accepted");
        expect(displacement.edits).toEqual([
            { section: "CS 2810-03.1", slot: "M0900", room: null },
            { section: "CS 2810-02.1", slot: null, room: null },
        ]);
        expect(editor.summary().root).toBe(occupiedRoot);
        editor.stagePlacement(displacement);
        expect(editor.draftReports().timetable.meetings.find(m => m.meeting.code === "CS 2810-03.1")?.placement?.slot.name).toBe("M0900");
        expect(editor.score()!.levels).toEqual(beforeMove.levels.map((v,i) => v + targets[0].score_delta[i]));
        expect(editor.destinations("CS 2810-02.1")[0].displaced).toEqual(["CS 2810-03.1"]);
        expect(editor.timetable().meetings.find(row => row.meeting.code === "CS 2810-02.1")?.placement)
            .toMatchObject({slot: {name:"M0900", days:1, start:540, duration:50}, room:null});
        expect(editor.preview()?.placements).toHaveLength(2);
        const reverse = editor.reviewMove({ section: "CS 2810-02.1", slot: "M0900" });
        expect(reverse.decision.status).toBe("accepted");
        expect(reverse.edits).toEqual([
            { section: "CS 2810-02.1", slot: "M0900", room: null },
            { section: "CS 2810-03.1", slot: null, room: null },
        ]);
        expect(editor.preview()?.placements).toHaveLength(2);

        expect((await editor.commit()).status).toBe("saved");

        editor.begin();
        await editor.editInput({ action:"edit", ref:course, fields:{ requested_sections:7, planned:false, faculty_pool:["Ross Example"] } });
        await editor.editInput({ action:"edit", ref:{kind:"faculty",key:"Ross Example"},fields:{planned:false} });
        const reports = editor.draftReports();
        expect(reports.lints.map(l => l.kind)).toContain("course.section_count");
        expect(reports.lints.map(l => l.kind)).toContain("course.unplanned");
        expect(reports.lints.map(l => l.kind)).toContain("section.unplanned_faculty");
        expect(editor.lints().some(l => l.kind === "course.section_count")).toBe(false);
        expect(editor.reviewDraft()?.status).toBe("accepted");
        editor.rollback();

        const submit = await editor.reviewPolicy([{kind:"closure", department:"Computing", closed:true, note:"Ready"}]);
        expect(editor.submissionHistory()).toEqual([]);
        await editor.applyPolicy(submit);
        expect(editor.policy()?.closed_departments).toContain("Computing");
        expect(editor.submissionHistory()).toEqual([expect.objectContaining({department:"Computing",actor:"Admin",closed:true,note:"Ready"})]);
        await editor.applyPolicy(await editor.reviewPolicy([{kind:"closure",department:"Computing",closed:false}]));
        expect(editor.submissionHistory().map(e=>e.closed)).toEqual([true,false]);
        expect(editor.policy()?.closed_departments).toEqual([]);

        const stalePolicy = await editor.reviewPolicy([{ kind: "protectedScorePrefix", count: 11 }]);
        const policy = await editor.reviewPolicy([
            { kind: "protectedScorePrefix", count: 10 },
            { kind: "departmentAccess", name: "ross-own", department: "Computing",
                account: "Ross Example", access: "ownPreferences", enabled: true },
        ]);
        expect(policy.result.grants.find((grant) => grant.grantee === "Ross Example")).toMatchObject({
            action: "FacultyPreferences", issuer: "Admin",
            scope: { target: { record: "preferences/Ross Example" }, within_department: "Computing" },
        });
        expect(editor.summary().root).toBe(policy.root);
        const policyRoot = await editor.applyPolicy(policy);
        expect(editor.summary().root).toBe(policyRoot);
        await expect(editor.applyPolicy(stalePolicy)).rejects.toThrow("before-values differ");
        expect(editor.allowsAction("AdministerPassword", "account/Ross Example")).toBe(true);
        expect(editor.allowsAction("AdministerPassword", "account/Absent")).toBe(false);
        const beforePassword = editor.summary().root;
        await editor.setPassword("Ross Example", "initial faculty");
        expect(editor.summary().root).toBe(beforePassword);
        const faculty = await connect(endpoint, { credentials: { account: "Ross Example", password: "initial faculty" } });
        try {
            const original = { kind: "faculty", key: "Ross Example" } as const;
            const renamed = { kind: "faculty", key: "Ross Renamed" } as const;
            expect(faculty.allowsAction("FacultyPreferences", "preferences/Ross Example")).toBe(true);
            expect(faculty.allowsAction("ChangeOwnPassword", "account/Ross Example")).toBe(true);
            expect(faculty.allowsAction("ChangeOwnPassword", "account/Admin")).toBe(false);
            expect(faculty.allowsAction("AdministerPassword", "account/Ross Example")).toBe(false);
            const placementGrant = { kind: "issueGrant", name: "ross-personal-window", grantee: original.key,
                action: "PersonalPlacement", scope: { kind: "department", department: "Computing" } } as const;
            await editor.applyPolicy(await editor.reviewPolicy([placementGrant]));
            await until(() => faculty.summary().root === editor.summary().root &&
                faculty.allowsAction("PersonalPlacement", "assignment/CS 2810-02.1"));
            const swap = faculty.reviewMove({ section: "CS 2810-02.1", slot: "M0900" });
            expect(swap.decision.status).toBe("accepted");
            faculty.stagePlacement(swap);
            const captured = faculty.preview()?.placements;
            const revoke = await editor.reviewPolicy([
                { kind: "revokeGrant", name: placementGrant.name },
            ]);
            expect(revoke.revocations).toHaveLength(1);
            expect(revoke.revocations[0].removed).toMatchObject({grantee:original.key, action:"PersonalPlacement"});
            expect(revoke.revocations[0].sources).toEqual([]);
            const revokedRoot = await editor.applyPolicy(revoke);
            await expect(faculty.commit()).rejects.toThrow("outside the acting authority");
            expect(editor.summary().root).toBe(revokedRoot);
            expect(faculty.preview()?.state).toBe("open");
            expect(faculty.preview()?.placements).toEqual(captured);
            await until(() => faculty.summary().root === revokedRoot);
            expect(faculty.reviewDraft()?.status).toBe("denied");
            const reopenedRoot = await editor.applyPolicy(await editor.reviewPolicy([
                placementGrant,
                { kind: "departmentAccess", name: "ross-own", department: "Computing",
                    account: original.key, access: "ownPreferences", enabled: false },
            ]));
            await until(() => faculty.summary().root === reopenedRoot);
            expect(faculty.allowsAction("FacultyPreferences", "preferences/Ross Example")).toBe(true);
            await expect(faculty.commit()).rejects.toThrow("Review the current placement draft");
            expect(faculty.reviewDraft()?.status).toBe("accepted");
            expect((await faculty.commit()).status).toBe("saved");
            await until(() => editor.summary().root === faculty.summary().root);

            await editor.applyPolicy(await editor.reviewPolicy([{
                kind: "imposeRestriction", name: "pause-ross-preferences", actor: original.key,
                action: "FacultyPreferences",
                scope: { kind: "resource", resource: "preferences/Ross Example", withinDepartment: "Computing" },
            }]));
            await until(() => faculty.summary().root === editor.summary().root &&
                !faculty.allowsAction("FacultyPreferences", "preferences/Ross Example"));
            await editor.applyPolicy(await editor.reviewPolicy([{ kind: "removeRestriction", name: "pause-ross-preferences" }]));
            await until(() => faculty.summary().root === editor.summary().root &&
                faculty.allowsAction("FacultyPreferences", "preferences/Ross Example"));
            await editor.editInput({ action: "rename", ref: original, to: renamed.key });
            await until(() => faculty.summary().root === editor.summary().root &&
                faculty.allowsAction("FacultyPreferences", "preferences/Ross Renamed"));
            expect(faculty.allowsAction("ChangeOwnPassword", "account/Ross Renamed")).toBe(true);
            expect(faculty.allowsAction("ChangeOwnPassword", "account/Ross Example")).toBe(false);
            await faculty.setPassword(renamed.key, "updated faculty");
            await editor.editInput({ action: "rename", ref: renamed, to: original.key });
            await until(() => faculty.summary().root === editor.summary().root &&
                faculty.allowsAction("FacultyPreferences", "preferences/Ross Example"));
            await expect(faculty.setPassword("Admin", "replacement")).rejects.toThrow("outside the acting authority");
            await editor.setPassword("Ross Example", null);
            await expect(faculty.setPassword("Ross Example", "after reset")).rejects.toThrow("invalid or expired credentials");
        } finally { faculty.close(); }

        await editor.applyPolicy(await editor.reviewPolicy([
            { kind: "departmentAccess", name: "ross-own", department: "Computing",
                account: "Ross Example", access: "ownPreferences", enabled: false },
        ]));

        const onboard = { kind: "collegeRole", account: "College Collaborator", granted: true, createAccount: true } as const;
        const onboarding = await editor.reviewPolicy([onboard]);
        expect(onboarding.result.college_administrators).toContain(onboard.account);
        expect(onboarding.result.password_self_service).toContain(onboard.account);
        expect(editor.summary().root).toBe(onboarding.root);
        expect(editor.allowsAction("AdministerPassword", "account/College Collaborator")).toBe(false);
        await editor.applyPolicy(onboarding);
        await expect(connect(endpoint, { credentials: { account: onboard.account, password: "unissued" } }))
            .rejects.toThrow("invalid or expired credentials");
        await expect(editor.reviewPolicy([onboard])).rejects.toThrow("conflicts with an existing name");
        await editor.setPassword(onboard.account, "initial collaborator");
        const collaborator = await connect(endpoint, {
            credentials: { account: onboard.account, password: "initial collaborator", actingRole: "college-admin" },
        });
        try {
            expect(collaborator.allowsAction("Grant", "term")).toBe(true);
            expect(collaborator.allowsAction("ChangeOwnPassword", "account/College Collaborator")).toBe(true);
            await editor.applyPolicy(await editor.reviewPolicy([
                { kind: "collegeRole", account: onboard.account, granted: false },
            ]));
            await until(() => collaborator.summary().root === editor.summary().root &&
                !collaborator.allowsAction("Grant", "term"));
            expect(collaborator.allowsAction("ChangeOwnPassword", "account/College Collaborator")).toBe(true);
        } finally { collaborator.close(); }

        await exerciseUnknownCommit(room);

    } finally {
        editor.close();
        peer.close();
    }
}

async function exerciseUnknownCommit(room: { kind: "room"; key: string }): Promise<void> {
    const sent: Uint8Array[] = [];
    const proxy = Bun.serve({
        hostname: "127.0.0.1", port: 0, idleTimeout: 0,
        async fetch(request) {
            const path = new URL(request.url).pathname;
            const body = await request.arrayBuffer();
            const committing = path.endsWith("/Commit");
            if (committing) sent.push(new Uint8Array(body));
            const forwarded = await fetch(endpoint + path, { method: request.method, body, headers: request.headers });
            if (committing && sent.length === 1) {
                await forwarded.arrayBuffer();
                return new Response(null, { status: 503 });
            }
            return new Response(forwarded.body, { status: forwarded.status, headers: forwarded.headers });
        },
    });
    try {
        const client = await connect(proxy.url.href, { credentials });
        try {
            await expect(client.editInput({ action: "edit", ref: room, fields: { capacity: 77 } }))
                .rejects.toThrow("outcome unknown");
            expect(client.preview()?.state).toBe("outcome-unknown");
            expect(() => client.rollback()).toThrow("outcome is unknown");
            expect((await client.commit()).status).toBe("saved");
            expect(sent).toHaveLength(2);
            expect(sent[1]).toEqual(sent[0]);
            expect(client.readInput(room)?.value).toMatchObject({ capacity: 77 });
        } finally { client.close(); }
    } finally { await proxy.stop(true); }
}

test("shared and supplemental meetings, faculty exceptions and reference renames survive restart", async () => {
    const client = await connect(endpoint, { credentials });
    const department = "Meeting department", course = "TEST 1010", teacher = "Meeting teacher";
    const first = course + "-01B", second = course + "-02B", third = course + "-03B";
    const ref = (key: string) => ({ kind: "section", key } as const);
    const base = { course };
    const slots = ["testM", "testT", "testW"];
    try {
        client.begin();
        await client.editInput({ action: "add", ref: { kind: "department", key: department }, fields: {} });
        await client.editInput({ action: "add", ref: { kind: "course", key: course }, fields: { department, title: "Meetings",
            workload_credits: 3, minimum_contact_hours: 1, maximum_contact_hours: 1 } });
        await client.editInput({ action: "add", ref: { kind: "faculty", key: teacher }, fields: { department } });
        for (const [index, key] of slots.entries()) {
            await client.editInput({ action: "add", ref: { kind: "slot", key }, fields: { days: index === 2 ? 12 : 1 << index, start: 540, duration: index === 2 ? 50 : 100 } });
        }
        await client.editInputs(addSection(first,{...base,faculty:[teacher],allocations:[{faculty:teacher,credits:2.5}]},{slots}));
        await client.editInput({action:"add",ref:ref(second),fields:{...base,faculty:[teacher]}});
        await client.editInput(shareMeeting(second+".1",first+".1","Shared lecture"));
        await client.editInput({action:"edit",ref:{kind:"section_meeting",key:second+".1"},fields:{slots:[slots[0]]}});
        await client.editInputs(addSection(third,{...base,faculty:[teacher]},{slots}));
        await client.editInput(concurrentTeaching(third+".1",first+".1",teacher,"Nominal booking"));
        for (const code of [first,second]) await client.editInputs(supplementalInstruction(code+".2",{slots}));
        await client.editInput({ action: "add", ref: { kind: "preferences", key: teacher }, fields: { days: 7, requests: [
            { kind: 10, section: null, slot: null, other_faculty: null, minutes: null, targets: [first + ".1", third], effective_priority: null },
        ] } });
        expect(client.reviewDraft()?.status).toBe("accepted");
        await client.commit();
        const viewer = await startClient(endpoint);
        try {
            const query = from("section", first).select("code").include("footnotes", "kind", "summary", "related");
            expect(viewer.live.query(query).rows[0].footnotes.map(note => note.fields)).toContainEqual({
                kind: "shared_meeting", summary: `Shares one meeting with ${second}.`,
                related: [{kind:"section", key:second}],
            });
            expect(viewer.live.query(from("section", third).via("footnotes").count()).rows).toEqual([0]);
        } finally { viewer.close(); }
        const review = client.reviewPlacement([
            { section: second + ".1", slot: slots[0] }, { section: third + ".1", slot: slots[0] },
            { section: first + ".2", slot: slots[1] }, { section: second + ".2", slot: slots[2] },
        ], client.summary().placement === "absent");
        expect(review.decision.status).toBe("accepted");
        expect(review.edits[0].section).toBe(first + ".1");
        client.stagePlacement(review);
        await client.commit();
        expect(client.reviewPlacement([{ section: first + ".2", slot: slots[0] }]).decision.status).toBe("invalid");
        expect(client.lints().some(l => l.kind === "preference.inactive" && l.subject.key === teacher)).toBe(true);
        expect(client.lints().some(l => l.kind === "section.faculty_overlap" && l.subject.key === third+".1")).toBe(true);
        expect(client.lints().some(l => l.kind === "section.contact_time" && l.subject.key.startsWith(course))).toBe(false);
        const meetingId = client.inputs("section_meeting").find(row=>row.ref.key===first+".1")?.value.meeting_id;
        const joinId = client.inputs("meeting").find(row=>row.ref.key===first+".1")?.value.join_id;
        if (!meetingId || !joinId) throw Error("Missing stable meeting identities");
        expect(meetingId).toMatch(/^[1-9][0-9]*$/);
        expect(joinId).toMatch(/^[1-9][0-9]*$/);
        const removeByJoin = `changes { before { assignment { section: "join-id:${joinId}" slot: "${slots[0]}" } } }`;
        await commit("unplace stable join", removeByJoin);
        await until(() => client.timetable().meetings.some(row => row.meeting.code === first+".1" && !row.placement));
        await client.editInput({ action: "rename", ref: ref(first), to: course + "-04B" });
        expect(client.readInput({kind:"section_meeting",key:second+".1"})?.value).toMatchObject({ meeting: course + "-04B.1" });
        await commit("unplace stable join", removeByJoin);
        await commit("place renamed join", `changes { after { assignment { section: "join-id:${joinId}" slot: "${slots[0]}" } } }`);
        await until(() => client.timetable().meetings.some(row => row.meeting.code === course+"-04B.1" && row.placement?.slot.name === slots[0]));
        const root = client.summary().root;
        client.close();
        await stop();
        await start();
        const restored = await connect(endpoint, { credentials });
        try {
            expect(restored.summary().root).toBe(root);
            expect(restored.meetingSelector({meetingId})).toBe(course+"-04B.1");
            expect(restored.meetingSelector({joinId})).toBe(course+"-04B.1");
            expect(restored.meetingSelector({meetingId:"0"})).toBeUndefined();
            expect(restored.readInput({kind:"section_meeting",key:course+"-04B.1"})?.value).toMatchObject({meeting_id:meetingId});
            expect(restored.readInput({kind:"section_meeting",key:second+".1"})?.value).toMatchObject({slots:[slots[0]]});
            expect(restored.readInput({kind:"meeting",key:course+"-04B.1"})?.value).toMatchObject({join_id:joinId});
            expect(restored.readInput(ref(course+"-04B"))?.value).toMatchObject({allocations:[{faculty:teacher,credits:2.5}]});
            expect(restored.readInput({kind:"section_meeting",key:course + "-04B.2"})?.value).toMatchObject({
                meeting: course + "-04B.2", attending_faculty: { names: [] },
                counts_toward_contact: false, participates_in_curriculum: null,
            });
            expect(restored.readInput({kind:"meeting",key:third+".1"})?.value).toMatchObject({ overlaps: [{ other: course + "-04B.1" }] });
            expect(restored.readInput({ kind: "preferences", key: teacher })?.value).toMatchObject({ requests: [{ targets: [third, course + "-04B.1"] }] });
            expect(restored.readInput({kind:"meeting",key:second+".1"})?.value).toMatchObject({slots});
            expect(restored.reviewPlacement([{section:second+".1",slot:null}]).edits[0].section).toBe(course+"-04B.1");
            const grants = ["SectionDelivery", "SectionRoomOptions", "SectionTimeOptions", "SectionRoster", "SectionListings", "SupplementalInstruction", "Placement"].map(action => ({
                kind: "issueGrant" as const, name: "test-" + action, grantee: teacher, action,
                scope: { kind: "department" as const, department },
            }));
            await restored.applyPolicy(await restored.reviewPolicy(grants));
            await restored.setPassword(teacher, "test membership");
            const delegate = await connect(endpoint, {credentials:{account:teacher,password:"test membership"}});
            try {
                const ref = {kind:"meeting",key:second+".2"} as const;
                expect(delegate.allowsAction("SupplementalInstruction", "meeting/" + ref.key)).toBe(true);
                delegate.begin();
                await delegate.editInput({action:"edit",ref,fields:{schedule_type:"lecture"}});
                expect(delegate.reviewDraft()?.status).toBe("denied");
                delegate.rollback();
                const link = {kind:"section_meeting",key:ref.key} as const;
                delegate.begin();
                await delegate.editInputs(supplementalInstruction(second+".3", {slots}));
                const placement = delegate.reviewPlacement([{section:second+".3",slot:slots[1]}]);
                expect(placement.decision.status, JSON.stringify(placement.decision)).toBe("accepted");
                delegate.stagePlacement(placement);
                await delegate.commit();
                expect(delegate.readInput({kind:"section_meeting",key:second+".3"})?.value).toMatchObject({counts_toward_contact:false});
                delegate.begin();
                await delegate.editInput({action:"edit",ref:link,fields:{counts_toward_contact:true}});
                expect(delegate.reviewDraft()?.status).toBe("denied");
                delegate.rollback();
            } finally { delegate.close(); }
        } finally { restored.close(); }
    } finally { client.close(); }
}, 15000);

test("browser recovery keeps the last verified snapshot until bulk fallback succeeds", async () => {
    let fault: "bulk" | "branch" | "expired" | "expired-bulk" | undefined = "bulk";
    let reports = 0;
    const proxy = Bun.serve({
        hostname: "127.0.0.1", port: 0, idleTimeout: 0,
        async fetch(request) {
            const path = new URL(request.url).pathname;
            const nodes = path.endsWith("/GetNodes");
            if (nodes && (fault === "expired" || fault === "expired-bulk")) {
                return new Response(new Uint8Array(), {
                    headers: { "content-type": "application/grpc-web+proto", "grpc-status": "9" },
                });
            }
            if (path.endsWith("/ReportReconciliation")) {
                reports++;
                return new Response(null, { status: 503 });
            }
            const response = await fetch(endpoint + path, {
                method: request.method, body: await request.arrayBuffer(), headers: request.headers,
            });
            if ((nodes && fault === "branch") || (path.endsWith("/BulkLoad") && (fault === "bulk" || fault === "expired-bulk"))) {
                // Change the final child hash or leaf value while preserving protobuf and gRPC framing.
                const bytes = new Uint8Array(await response.arrayBuffer());
                const length = new DataView(bytes.buffer).getUint32(1);
                bytes[4 + length] ^= 1;
                return new Response(bytes, { headers: response.headers });
            }
            return new Response(response.body, { status: response.status, headers: response.headers });
        },
    });
    const controller = new AbortController();
    const editor = await connect(endpoint, { credentials });
    try {
        await expect(connect(proxy.url.href)).rejects.toThrow("snapshot does not match its root");
        fault = "branch";
        const reader = await connect(proxy.url.href, { signal: controller.signal });
        const before = reader.summary();
        const events: SessionEvent[] = [];
        reader.subscribe(event => events.push(event));
        const ref = { kind: "building", key: "Recovery test" } as const;
        await editor.editInput({ action: "add", ref, fields: {} });
        const reconnecting = (message: string) => events.some(event => event.type === "connection"
            && event.state.phase === "reconnecting" && event.state.message.includes(message));
        await until(() => reconnecting("invalid Merkle branch"));
        expect(reader.summary()).toEqual(before);
        expect(reader.readInput(ref)).toBeUndefined();
        fault = "expired-bulk";
        await until(() => reconnecting("snapshot does not match its root"));
        expect(reader.summary()).toEqual(before);
        expect(reports).toBe(0);
        fault = "expired";
        await until(() => reader.connection.phase === "ready" && reports === 1);
        expect(reader.summary()).toEqual(editor.summary());
        expect(reader.readInput(ref)).toEqual(editor.readInput(ref));
        expect(events.filter(event => event.type === "update")).toHaveLength(1);
        controller.abort();
        reader.close();
        expect(reader.connection.phase).toBe("closed");
        expect(reader.summary()).toEqual(editor.summary());
        expect(events.filter(event => event.type === "connection" && event.state.phase === "closed")).toHaveLength(1);
        await editor.editInput({ action: "delete", ref });
        expect(reader.readInput(ref)).toBeDefined();
    } finally {
        controller.abort();
        editor.close();
        await proxy.stop(true);
    }
}, 10000);

test("published API traverses both directions, isolates draft and verifies reviews", async () => {
    const session = await startClient(endpoint, { credentials });
    try {
        const payload = ["Fall",{query:{steps:[],from:{kind:"section"}},op:"query"},[]];
        expect(canonical_digest("marmot-read-v1",JSON.stringify(payload))).toBe("c5ad4d065c6da86b1384516c2467f0fc64c5302464f5b38102bea6b0b2239c82");
        const name = "Graph department";
        const query = from("department", name).via("programs").select("name").include("owner", "name");
        const initial = session.live.batch({ matching: query, unrelated: from("department", "Absent").select() });
        expect(session.live.validate([session.draft.query(query).receipt])).toEqual([expect.objectContaining({status:"unavailable"})]);
        const counts: number[] = [];
        const stop = session.live.watch(query, (event) => {
            if (event.status === "ready") counts.push(event.snapshot.rows.length);
        });
        const department = { kind: "department", key: name } as const;
        const program = { kind: "program", key: "Graph program" } as const;
        await session.draft.stage([
            { action: "add", ref: department, fields: {} },
            { action: "add", ref: program, fields: { department: name } },
        ]);
        expect(session.draft.query(query).rows[0].owner[0].ref).toEqual(department);
        expect(counts).toEqual([0]);
        const review = session.draft.review();
        expect(review.decision?.status).toBe("accepted");
        await expect(session.draft.commit(structuredClone(review))).rejects.toThrow();
        await session.draft.commit(review);
        expect(counts).toEqual([0, 1]);
        const validated = session.live.validate([initial.receipts.matching, initial.receipts.unrelated]);
        expect(validated.map(v => v.status)).toEqual(["changed","matched"]);
        expect(validated[0]).toMatchObject({receipt:session.live.query(query).receipt});
        stop();
        expect(session.live.query(JSON.parse(JSON.stringify(query))).rows).toEqual(session.live.query(query).rows);
        expect(session.live.explain(program, "owner", department).present).toBe(true);
        expect(() => session.live.query({ from: program, steps: [{ via: "missing" }] })).toThrow();
    } finally {
        session.close();
    }
});

test("dynamic program authority follows selectors and separates roster from soft priority", async () => {
    const admin = await startClient(endpoint, { credentials });
    const department = "Graph CS",
        program = "Graph MS",
        faculty = "Graph Jeff",
        other = "Graph colleague";
    const group = { kind: "conflict_group", key: "Core", department, program } as const;
    const section = { kind: "section", key: "SD 6100-01" } as const;
    const scope = { kind: "program", name: program, withinDepartment: department } as const;
    try {
        await admin.draft.stage([
            { action: "add", ref: { kind: "department", key: department }, fields: {} },
            { action: "add", ref: { kind: "department", key: "Graph Math" }, fields: {} },
            { action: "add", ref: { kind: "program", key: program }, fields: { department } },
            { action: "add", ref: { kind: "faculty", key: faculty }, fields: { department } },
            { action: "add", ref: { kind: "faculty", key: other }, fields: { department: "Graph Math" } },
            ...["SD 6100", "CS 6100"].flatMap((code) => [
                {
                    action: "add" as const,
                    ref: { kind: "course" as const, key: code },
                    fields: { department, title: code },
                },
                {
                    action: "add" as const,
                    ref: { kind: "section" as const, key: code + "-01" },
                    fields: { course: code, unscheduled: true },
                },
            ]),
            { action: "add", ref: group, fields: { courses: ["SD 6100", "CS 6100"], priority: 4 } },
        ]);
        const review = admin.draft.review();
        expect(review.decision).toMatchObject({ status: "accepted" });
        await admin.draft.commit(review);
        await admin.setPassword(faculty, "example");
        await admin.policy.commit(
            await admin.policy.review([
                {
                    kind: "issueGrant",
                    grantee: faculty,
                    action: "SectionRoster",
                    name: "SD roster",
                    scope: { ...scope, subject: "SD" },
                },
                { kind: "issueGrant", grantee: faculty, action: "ConflictPriority", name: "MS priority", scope },
            ]),
        );
        const s = await startClient(endpoint, { credentials: { account: faculty, password: "example" } });
        try {
            const selected = from("section").exists("programs", from("program", program));
            expect(s.live.query(selected.count()).rows).toEqual([2]);
            const query = selected.select("code");
            const page = s.live.page(query, 1);
            expect(s.live.page(query, 1, page.next!).receipt).toEqual(s.live.query(query).receipt);
            expect(s.live.page(query, 1, page.next!).rows[0].ref).toEqual(section);
            expect(s.live.batch({ all: query, sd: selected.prefix("code", "SD ").select() }).rows[0].sd).toHaveLength(
                1,
            );
            expect(s.live.explain(section, "programs", { kind: "program", key: program }).sources).toEqual([group]);
            expect(
                s
                    .check([
                        { action: "SectionRoster", ref: section },
                        { action: "SectionRoster", ref: { kind: "section", key: "CS 6100-01" } },
                        { action: "FacultyProfile", ref: { kind: "faculty", key: other } },
                        { action: "ConflictPriority", ref: group },
                        { action: "ProgramRequirements", ref: group },
                    ])
                    .map((x) => x.allowed),
            ).toEqual([true, false, false, true, false]);
            const limited = await startClient(endpoint,{credentials:{dependent:await s.dependents.issue(300,["SD roster"])}});
            try {
                expect(limited.check([{action:"SectionRoster",ref:section},{action:"ConflictPriority",ref:group}]).map(d=>d.allowed)).toEqual([true,false]);
                await limited.draft.stage([{action:"edit",ref:group,fields:{priority:3}}]);
                expect(limited.draft.review().decision?.status).toBe("denied");
            } finally { limited.close(); }
            await s.draft.stage([
                { action: "link", ref: section, via: "instructors", to: { kind: "faculty", key: other } },
                { action: "edit", ref: group, fields: { priority: 3 } },
            ]);
            const ready = s.draft.review();
            expect(ready.decision).toMatchObject({ status: "accepted" });
            await s.draft.commit(ready);
            expect(() => s.live.page(query, 1, page.next!)).toThrow("Stale");
            await s.draft.stage([{ action: "edit", ref: group, fields: { courses: [] } }]);
            expect(s.draft.review().decision?.status).toBe("denied");
            s.draft.discard();
            const delegated = await startClient(endpoint,{credentials:{dependent:await s.dependents.issue(300,["MS priority"])}});
            try {
                await delegated.draft.stage([{action:"edit",ref:group,fields:{priority:4}}]);
                expect(delegated.draft.review().decision?.status).toBe("accepted");
                await admin.policy.commit(await admin.policy.review([{kind:"revokeGrant",name:"MS priority"}]));
                await until(()=>!delegated.check([{action:"ConflictPriority",ref:group}])[0].allowed);
                expect(delegated.draft.review().decision?.status).toBe("denied");
                expect((await s.dependents.list()).some(child=>child.restricted && child.grants.length===0)).toBe(true);
            } finally {delegated.close();}
            await admin.draft.stage([{ action: "edit", ref: group, fields: { courses: ["CS 6100"] } }]);
            await admin.draft.refresh();
            await admin.draft.commit(admin.draft.review());
        } finally {
            s.close();
        }
        const a = "SD 6100-02", b = "CS 6100-02";
        await admin.draft.stage([
            ...addSection(a, {course: "SD 6100"}, {cross_listed: true, manager: department}),
            {action: "add", ref: {kind:"section", key:b}, fields: {course: "CS 6100", workload_credits: 0}},
            shareMeeting(b+".1", a+".1", "Cross-listing"),
        ]);
        await admin.draft.commit(admin.draft.review());
        const teacher = {kind:"faculty", key:faculty} as const;
        const member = {kind:"section", key:b} as const;
        await admin.draft.stage([{action:"link", ref:member, via:"instructors", to:teacher}]);
        const instructors = (code: string) => admin.draft.query(from("section",code).select("faculty")).rows[0].fields.faculty;
        expect(instructors(a)).toEqual([faculty]);
        expect(instructors(b)).toEqual([faculty]);
        await admin.draft.commit(admin.draft.review());
        await admin.draft.stage([{action:"unlink", ref:member, via:"instructors", to:teacher, scope:"section"}]);
        expect(instructors(a)).toEqual([faculty]);
        expect(instructors(b)).toEqual([]);
        await admin.draft.commit(admin.draft.review());
        const owners = from("section", "CS 6100-01").select("code").include("owner", "name");
        expect(admin.live.query(owners).rows[0].owner[0].ref.key).toBe(department);
        await admin.draft.stage([{ action: "edit", ref: { kind: "course", key: "CS 6100" }, fields: { department: "Graph Math" } }]);
        expect(admin.draft.query(owners).rows[0].owner[0].ref.key).toBe("Graph Math");
        await admin.draft.commit(admin.draft.review());
        expect(admin.live.query(owners).rows[0].owner[0].ref.key).toBe("Graph Math");
        const pair=["SD 6100-03.1","CS 6100-03.1"];
        await admin.draft.stage([
            {action:"add",ref:{kind:"slot",key:"graphTue"},fields:{days:2,start:575,duration:50}},
            ...addSection("SD 6100-03",{course:"SD 6100"},{slots:["graphTue"]}),
            ...addSection("CS 6100-03",{course:"CS 6100"},{slots:["graphTue"]}),
        ]);
        await admin.draft.commit(admin.draft.review());
        if (admin.live.query(from("placement").count()).rows[0] === 0) {
            admin.draft.stagePlacement(admin.draft.reviewPlacement([], true));
            await admin.draft.commit(admin.draft.review());
        }
        const appointment = { kind: "issueGrant", name: "Graph appointment", grantee: faculty,
            action: "AppointPreferenceEditor", scope: {kind: "department", department} } as const;
        const independent = { ...appointment, name: "Graph independent", action: "FacultyPreferences" };
        const scheduling = ["ManageMeetingJoin","SectionTimeOptions","SectionRoomOptions","HandoffMeeting","Placement"].map(action =>
            ({...appointment, action, name:"Graph "+action}));
        const secondSource = {...appointment, name:"Graph second appointment"};
        await admin.policy.commit(await admin.policy.review([appointment,secondSource,independent,...scheduling,{kind:"protectedScorePrefix",count:10}]));
        const fresh = await startClient(endpoint, { credentials: { account: faculty, password: "example" } });
        try {
            const satellite = {kind:"meeting",key:pair[1]} as const;
            const canEdit = () => fresh.check([{action:"SectionTimeOptions",ref:satellite}])[0].allowed;
            expect(canEdit()).toBe(false);
            const meetingIds = pair.map(code => {
                const id = fresh.live.query(from("section_meeting",code).select("meeting_id")).rows[0].fields.meeting_id;
                if (!id) throw Error("Missing meeting ID");
                return id;
            });
            await fresh.draft.joinMeetings(meetingIds,{manager:department,reason:"Shared lecture",crossListed:true});
            const formation=fresh.draft.review();
            expect(formation.decision?.status,JSON.stringify(formation.decision)).toBe("accepted");
            await fresh.draft.commit(formation);
            expect(canEdit()).toBe(true);
            const identity=()=>fresh.live.query(from("meeting",pair[0]).select("join_id")).rows[0].fields.join_id;
            const firstJoin=identity();
            if (!firstJoin) throw Error("Missing join ID");
            const joint = fresh.live.query(from("prepared_join",firstJoin).select("cross_listed").include("components","meeting_id"));
            expect(joint.rows[0].fields.cross_listed).toBe(true);
            expect(joint.rows[0].components.map(row=>row.fields.meeting_id).sort()).toEqual([...meetingIds].sort());
            await fresh.draft.dissolveMeetingJoin(firstJoin);
            expect(fresh.draft.review().decision?.status).toBe("protected-score");
            fresh.draft.stagePlacement(fresh.draft.reviewPlacement([{section:pair[0],slot:"graphTue"}]));
            const dissolution=fresh.draft.review();
            expect(dissolution.decision?.status,JSON.stringify(dissolution.decision)).toBe("accepted");
            await fresh.draft.commit(dissolution);
            expect(identity()).toBeNull();
            expect(canEdit()).toBe(false);
            await fresh.draft.stage(joinMeetings(pair,{manager:department,reason:"Joint component"}));
            await fresh.draft.commit(fresh.draft.review());
            expect(identity()).not.toBe(firstJoin);
            const physical = {kind:"meeting", key:a+".1"} as const;
            const checkManager = () => fresh.check(["SectionTimeOptions","SectionRoomOptions","HandoffMeeting"].map(action=>({action,ref:physical}))).map(d=>d.allowed);
            const placements = () => fresh.check([a,b].map(code=>({action:"Placement",ref:{kind:"assignment" as const,key:code+".1"}}))).map(d=>d.allowed);
            const memberOptions = () => fresh.check(["SectionTimeOptions","SectionRoomOptions"].map(action=>({action,ref:{kind:"section_meeting" as const,key:b+".1"}}))).map(d=>d.allowed);
            expect(memberOptions()).toEqual([true,true]);
            expect(placements()).toEqual([true,true]);
            expect(checkManager()).toEqual([true,true,true]);
            await fresh.draft.stage([{action:"edit",ref:physical,fields:{manager:"Graph Math"}}]);
            const handoff = fresh.draft.review();
            expect(handoff.decision?.status).toBe("accepted");
            await fresh.draft.commit(handoff);
            expect(checkManager()).toEqual([false,false,false]);
            expect(placements()).toEqual([false,false]);
            expect(memberOptions()).toEqual([false,false]);
            await until(()=>admin.live.query(from("meeting",physical.key).select("manager")).rows[0].fields.manager==="Graph Math");
            await admin.draft.stage([{action:"edit",ref:physical,fields:{manager:department}}]);
            const restoreManager=admin.draft.review();
            expect(restoreManager.decision?.status).toBe("accepted");
            await admin.draft.commit(restoreManager);
            await until(()=>placements().every(Boolean));
            const appoint = {kind:"departmentAccess", name:"graph-local", account:faculty, department,
                enabled:true, access:"ownPreferences", source:appointment.name} as const;
            await expect(fresh.policy.review([{...appoint,source:independent.name}])).rejects.toThrow();
            await expect(fresh.policy.review([{...appoint,source:undefined}])).rejects.toThrow(/choose one appointment source/);
            await expect(admin.policy.review([{...appoint,source:undefined,department:"Graph Math"}])).rejects.toThrow();
            await fresh.policy.commit(await fresh.policy.review([appoint]));
            await until(()=>admin.live.query(from("authorization").selectAll()).rows[0].fields.grants.some(g=>g.parent===appointment.name));
            const loss = await admin.policy.review([{kind:"revokeGrant",name:appointment.name}]);
            const child = loss.revocations.find(r=>r.removed.parent===appointment.name);
            expect(child?.sources).toEqual([appointment.name]);
            expect(child?.remaining.map(g=>g.name)).toEqual([independent.name]);
            await admin.policy.commit(loss);
            expect(fresh.check([{ action: "SectionRoster", ref: section }])[0].allowed).toBe(false);
        } finally {
            fresh.close();
        }
    } finally {
        admin.close();
    }
});

test("proposal transfer checks exploration and preserves ordinary drafts", async () => {
    const receiver = await startClient(endpoint, {credentials});
    const sender = await startClient(endpoint);
    try {
        const ref = {kind:"department",key:"Proposal target"} as const;
        const query = from("department",ref.key).select();
        const receipt = sender.live.query(from("department").count()).receipt;
        const result = sender.proposals.simulate({
            principal:{account:credentials.account,actingRole:"college-admin"},
            changes:[{action:"add",ref,fields:{}}], preconditions:[receipt],queries:{after:query},
        });
        expect(result.decision?.status).toBe("accepted");
        expect(result.results?.after).toHaveLength(1);
        const proposal = JSON.parse(JSON.stringify(result.proposal));
        expect(sender.draft.state).toBeNull();
        const stop = new AbortController();
        const first = receiver.proposals.subscribe(stop.signal);
        const second = receiver.proposals.subscribe(stop.signal);
        expect((await first.next()).value).toEqual({type:"listening"});
        expect((await second.next()).value).toEqual({type:"listening"});
        expect(await sender.proposals.send("absent",proposal)).toBe(false);
        expect(await sender.proposals.send(credentials.account,proposal)).toBe(true);
        expect((await first.next()).value).toEqual({type:"proposal",proposal});
        expect((await second.next()).value).toEqual({type:"proposal",proposal});
        stop.abort();
        await first.return(undefined);
        await second.return(undefined);
        expect(sender.proposals.adopt(proposal).staged).toBe(false);
        expect(receiver.proposals.inspect(proposal).effectsChanged).toBe(false);
        expect(receiver.draft.state).toBeNull();
        expect(() => receiver.proposals.adopt({...proposal,description:"tamper"})).toThrow();
        await receiver.draft.stage([{action:"add",ref:{...ref,key:"Concurrent change"},fields:{}}]);
        expect(() => receiver.proposals.adopt(proposal)).toThrow();
        await receiver.draft.commit(receiver.draft.review());
        expect(receiver.proposals.adopt(proposal).staged).toBe(false);
        expect(receiver.draft.state).toBeNull();
        expect(receiver.proposals.adopt(proposal,{overridePreconditions:true}).staged).toBe(true);
        expect(receiver.draft.query(query).rows).toHaveLength(1);
        expect(receiver.live.query(query).rows).toHaveLength(0);
        const exported = receiver.proposals.export().proposal!;
        await receiver.draft.commit(receiver.draft.review());
        expect(() => receiver.proposals.adopt(exported,{overridePreconditions:true})).toThrow();
    } finally {
        receiver.close();
        sender.close();
    }
});

test("hosted MCP isolates calls and never grants publishing access", async () => {
    const client = await startClient(endpoint);
    const server = serve(client,0,endpoint,release);
    const rpc = (method:string,params:object={},origin=endpoint) => fetch(new URL("/mcp",server.url),{
        method:"POST",headers:{"Content-Type":"application/json",origin},
        body:JSON.stringify({jsonrpc:"2.0",id:1,method,params})
    });
    try {
        expect((await rpc("initialize",{},"https://unrelated.invalid")).status).toBe(403);
        expect((await (await rpc("initialize")).json()).result.serverInfo.version).toBe(release);
        const names = (await (await rpc("tools/list")).json()).result.tools.map((tool:{name:string})=>tool.name);
        expect(names).not.toContain("commit");
        const call = async (name: string, args: object) => {
            const response = await rpc("tools/call", {name, arguments: args});
            const {result} = await response.json();
            expect(result.isError).not.toBe(true);
            return JSON.parse(result.content[0].text);
        };
        const ref = {kind: "department", key: "Temporary"} as const;
        const query = from("department", ref.key).select();
        const queries = {test: query.expression};
        const {receipts} = await call("batch", {queries});
        const simulation = await call("simulate", {
            principal: {account: credentials.account, actingRole: "college-admin"},
            changes: [{action: "add", ref, fields: {}}],
            preconditions: [receipts.test],
            queries,
        });
        expect(simulation.decision.status).toBe("accepted");
        expect(simulation.results.test).toHaveLength(1);
        expect((await call("batch", {queries})).rows[0].test).toEqual([]);
        expect(client.draft.state).toBeNull();
        expect(client.account).toBeNull();

        const receiver = await startClient(endpoint, {credentials});
        const stop = new AbortController();
        const stream = receiver.proposals.subscribe(stop.signal);
        try {
            expect((await stream.next()).value).toEqual({type: "listening"});
            const handoff = {recipient: credentials.account, proposal: simulation.proposal};
            expect(await call("send", handoff)).toEqual({delivered: true});
            const event = (await stream.next()).value;
            if (event?.type !== "proposal") throw Error("Expected a proposal");
            expect(receiver.draft.state).toBeNull();
            expect(receiver.proposals.adopt(event.proposal).staged).toBe(true);
            expect(receiver.live.query(query).rows).toHaveLength(0);
            await receiver.draft.commit(receiver.draft.review());
            await until(() => client.live.query(query).rows.length === 1);
            const retry = await call("send", handoff);
            expect(retry.delivered).toBe(false);
            expect(retry.validations[0].status).toBe("changed");
        } finally {
            stop.abort();
            await stream.return(undefined);
            receiver.close();
        }
    } finally {
        await server.stop(true);
        client.close();
    }
});

test("dependent logins follow the parent and can be independently revoked", async () => {
    const parent = await startClient(endpoint,{credentials});
    const login = (dependent:string) => startClient(endpoint,{credentials:{dependent}});
    const first = await parent.dependents.issue(300);
    const child = await login(first);
    try {
        expect(child.actingRole).toBe("college-admin");
        await expect(child.dependents.issue(60)).rejects.toThrow();
        await expect(child.setPassword("Admin","forbidden")).rejects.toThrow();
        const ref = {kind:"department",key:"Child draft"} as const;
        await child.draft.stage([{action:"add",ref,fields:{}}]);
        await child.draft.commit(child.draft.review());
        const [info] = await parent.dependents.list();
        await parent.dependents.revoke(info.id);
        await expect(login(first)).rejects.toThrow();
        expect(await parent.dependents.list()).toEqual([]);
        const second = await parent.dependents.issue(300);
        await (await login(second)).logout();
        await expect(login(second)).rejects.toThrow();
        const third = await parent.dependents.issue(300);
        await parent.logout();
        await expect(login(third)).rejects.toThrow();
    } finally {child.close();parent.close();}
});

test("obsolete web release is rejected before bulk load",async()=>{
    const response=await fetch(endpoint+"/marmot.sync.v1.SnapshotSync/BulkLoad",{method:"POST",headers:{
        "content-type":"application/grpc-web+proto","x-grpc-web":"1","marmot-release":"stale"
    },body:new Uint8Array(5)});
    const body = await response.text();
    expect((response.headers.get("grpc-message")??"")+body).toContain("Upgrade");
});

test("a contained pair offers complete destinations and moves atomically", async () => {
    const admin = await startClient(endpoint, {credentials});
    const pair = ["PAIR 1000-01.1","PAIR 1000-02.1"];
    const fields = {course:"PAIR 1000"};
    const room = "Pair Lab";
    try {
        await admin.draft.stage([
            {action:"add",ref:{kind:"department",key:"Pair Dept"},fields:{}},
            {action:"add",ref:{kind:"course",key:fields.course},fields:{department:"Pair Dept",title:"Joint labs"}},
            {action:"add",ref:{kind:"room",key:room},fields:{capacity:35}},
            {action:"add",ref:{kind:"slot",key:"pairMW"},fields:{days:5,start:600,duration:100}},
            {action:"add",ref:{kind:"slot",key:"pairM"},fields:{days:1,start:600,duration:50}},
            {action:"add",ref:{kind:"slot",key:"pairW"},fields:{days:4,start:600,duration:50}},
            ...addSection("PAIR 1000-01",fields,{rooms:[room],requires_room:true,slots:["pairMW"]}),
            ...addSection("PAIR 1000-02",fields,{rooms:[room],requires_room:true,slots:["pairM","pairW"]}),
        ]);
        await admin.draft.commit(admin.draft.review());
        await admin.draft.stage(joinMeetings(pair,{relation:"contains",reason:"Joint introduction"}));
        await admin.draft.commit(admin.draft.review());
        const choices=admin.draft.destinations(pair[0]);
        expect(choices.map(d=>d.paired)).toEqual([[pair[1],"pairM"],[pair[1],"pairW"]]);
        expect(admin.draft.reviewPlacement([{section:pair[0],slot:"pairMW",room}]).decision.status).toBe("invalid");
        const place=admin.draft.reviewMove(choices[1]);
        expect(place.edits).toEqual([{section:pair[0],slot:"pairMW",room},{section:pair[1],slot:"pairW",room}]);
        admin.draft.stagePlacement(place);
        await admin.draft.commit(admin.draft.review());
        const remove=admin.draft.reviewMove({section:pair[1],slot:null});
        expect(remove.edits.map(edit=>edit.section).sort()).toEqual(pair);
        admin.draft.stagePlacement(remove);
        await admin.draft.commit(admin.draft.review());
    } finally {admin.close();}
});
