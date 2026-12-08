import { afterAll, beforeAll, expect, test } from "bun:test";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { connect, type Inspection, type SessionEvent } from "./index";

const serverBinary = new URL("../target/debug/marmot-server", import.meta.url).pathname;
const proto = new URL("../proto/sync.proto", import.meta.url).pathname;
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
let directory: string;
let process: Bun.Subprocess | undefined;
let endpoint: string;
let port: number;

async function start(): Promise<void> {
    process = Bun.spawn([serverBinary, join(directory, "term.db"), `127.0.0.1:${port}`], {
        stdout: "ignore", stderr: "inherit",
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
    const frame = new Uint8Array(encoded.stdout.length + 5);
    new DataView(frame.buffer).setUint32(1, encoded.stdout.length);
    frame.set(encoded.stdout, 5);
    const response = await fetch(`${endpoint}/marmot.sync.v1.Scheduling/Commit`, {
        method: "POST", body: frame, headers: { "content-type": "application/grpc-web+proto", "x-grpc-web": "1" },
    });
    const bytes = new Uint8Array(await response.arrayBuffer());
    const trailer = new DataView(bytes.buffer).getUint32(1) + 5;
    expect(new TextDecoder().decode(bytes.subarray(trailer + 5))).toContain("grpc-status:0");
}

async function until(predicate: () => boolean): Promise<void> {
    for (let i = 0; i < 150; i++) {
        if (predicate()) return;
        await sleep(20);
    }
    throw new Error("Expected client update did not arrive");
}

test("verified synchronization, scoped views, and optimistic input drafts", async () => {
    const client = await connect(endpoint);
    try {
        expect(client.summary().term).toBeNull();
        const events: SessionEvent[] = [];
        client.subscribe((event) => events.push(event));
        await commit("seed", `
            changes { after { term { name: "Test Term" } } }
            changes { after { department { name: "Computing" } } }
            changes { after { department { name: "Science" } } }
            changes { after { program { name: "Computing major" department: "Computing" } } }
            changes { after { faculty { name: "Ross Example" department: "Computing" } } }
            changes { after { availability { faculty: "Ross Example" windows { days: 1 start: 540 end: 600 } } } }
            changes { after { course { code: "CS 2810" department: "Computing" title: "Systems" } } }
            changes { after { course { code: "BIOL 1000" department: "Science" title: "Biology" } } }
            changes { after { section { code: "CS 2810-01" course: "CS 2810" department: "Computing" faculty: "Ross Example" } } }
            changes { after { conflict_group { department: "Computing" program: "Computing major" name: "Required courses" courses: "CS 2810" } } }
        `);
        await until(() => client.summary().term === "Test Term");
        expect(client.summary().placement).toBe("absent");
        expect(events.some((event) => event.type === "update" && event.changes.some((change) => change.action === "added"))).toBe(true);
        const courses = client.inspect({ kind: "courses", terms: ["cs", "2810"] });
        expect(courses).toHaveLength(1);
        expect(courses[0].related.find((group) => group.label === "Programs")?.items[0].summary).toContain("Computing major");
        expect(client.inspect({ kind: "courses", terms: ["ross"] })).toHaveLength(0);
        const faculty = client.inspect({ kind: "faculty", terms: ["ross"] })[0];
        expect(faculty.details.find((item) => item.label === "Availability")?.values).toEqual(["M 09:00–10:00"]);
        expect(faculty.related[0].items[0].summary).toContain("CS 2810-01");
        expect("details" in faculty.related[0].items[0]).toBe(false);

        client.selectScope({ level: "department", department: "Science" });
        expect(client.inspect({ kind: "faculty" })).toHaveLength(0);
        client.selectScope({ level: "program", department: "Computing", program: "Computing major" });
        expect(client.inspect({ kind: "courses" }).map(({ summary }) => summary)).toEqual(["CS 2810 · Systems (Computing)"]);
        client.selectScope({ level: "faculty", faculty: "Ross Example" });
        expect(client.inspect({ kind: "sections" })).toHaveLength(1);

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
            changes { before {
                section { code: "CS 2810-01" course: "CS 2810" department: "Computing" faculty: "Ross Example" }
            } }
        `);
        await until(() => client.connection.phase === "ready" && views.length === 3);
        expect(views[2]).toEqual([]);
        expect(events.some((event) => event.type === "update" && event.changes.some((change) => change.action === "removed"))).toBe(true);
        const fresh = await connect(endpoint);
        try { expect(fresh.summary().root).toBe(client.summary().root); } finally { fresh.close(); }
        unsubscribe();

        await exerciseEdits();
    } finally {
        client.close();
    }
}, 15_000);

async function exerciseEdits(): Promise<void> {
    const editor = await connect(endpoint);
    const peer = await connect(endpoint);
    const events: SessionEvent[] = [];
    editor.subscribe((event) => events.push(event));
    const course = { kind: "course", key: "CS 2810" } as const;
    const room = { kind: "room", key: "Room A" } as const;
    const section = { kind: "section", key: "CS 2810-01" } as const;
    try {
        expect((await editor.editInput({ action: "add", ref: room, fields: { capacity: 25 } })).status).toBe("saved");
        const saved = editor.summary().root;
        editor.begin();
        await editor.editInput({ action: "edit", ref: course, fields: { title: "Local title" } });
        await editor.editInput({ action: "edit", ref: room, fields: { capacity: 35 } });
        await editor.editInput({ action: "edit", ref: room, fields: { building: "Smith" } });
        expect(editor.summary().root).toBe(saved);
        expect(editor.preview()?.entries).toHaveLength(2);
        expect(editor.preview()?.entries[1].before?.value).toMatchObject({ capacity: 25 });
        expect(editor.readInput(room)?.value).toMatchObject({ capacity: 35, building: "Smith" });
        await until(() => peer.summary().root === saved);
        await peer.editInput({ action: "edit", ref: course, fields: { title: "Peer title" } });
        await until(() => events.some((event) => event.type === "stale"));
        const stale = editor.preview()?.entries[0];
        expect(stale?.before?.value).toMatchObject({ title: "Computer Systems" });
        expect(stale?.current?.value).toMatchObject({ title: "Peer title" });
        expect(stale?.stale).toBe(true);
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
        await editor.editInput({ action: "add", ref: section,
            fields: { course: course.key, department: "Computing", slots: ["M0900"], faculty: ["Ross Example"] } });
        await editor.commit();
        expect(events.some((event) => event.type === "update" && event.changes.some((change) =>
            change.record === "section" && change.location.startsWith("prepared /")))).toBe(true);
        expect(editor.summary().placement).toBe("absent");

        editor.begin();
        await editor.editInput({ action: "rename", ref: section, to: "CS 2810-02" });
        await editor.editInput({ action: "edit", ref: section, fields: { campus: "Main" } });
        await editor.commit();
        expect(editor.readInput(section)).toBeUndefined();
        expect(editor.readInput({ ...section, key: "CS 2810-02" })?.value).toMatchObject({ campus: "Main" });

        editor.selectScope({ level: "faculty", faculty: "Ross Example" });
        await expect(editor.editInput({ action: "edit", ref: course, fields: { title: "Outside scope" } }))
            .rejects.toThrow("outside the editable scope");
        editor.begin();
        await editor.editInput({ action: "edit", ref: { kind: "availability", key: "Ross Example" },
            fields: { windows: [{ days: 3, start: 540, end: 630 }] } });
        editor.rollback();
        expect(editor.preview()).toBeNull();

        await exerciseUnknownCommit(room);
        await exerciseRepl();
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
        const client = await connect(proxy.url.href);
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

async function exerciseRepl(): Promise<void> {
    const commands = [
        "edit slot -h", "help preferences", "begin",
        'add building "New Hall"',
        'add room "New Hall 100" building="New Hall" capacity=18',
        'edit availability "Ross Example" windows=MWF@09:00-12:00',
        'add preferences "Ross Example" days=MWF requests=day-off requests="avoid-slot|M0900"',
        'rollback room "New Hall 100"', "commit preview", "commit", 'input preferences "Ross Example"', "quit",
    ];
    const repl = Bun.spawn(["bun", "run", new URL("./repl.ts", import.meta.url).pathname, endpoint], {
        stdin: Buffer.from(commands.join("\n") + "\n"),
        stdout: "pipe", stderr: "pipe",
    });
    const [out, errors, code] = await Promise.all([
        new Response(repl.stdout).text(), new Response(repl.stderr).text(), repl.exited,
    ]);
    expect(errors).toBe("");
    expect(code).toBe(0);
    expect(out).toContain("duration=integer");
    expect(out).toContain("same-pattern|sections");
    expect(out).toContain("Withdrew room New Hall 100");
    expect(out).toContain("add preferences Ross Example");
    expect(out).toContain("Saved.");
    expect(out).toContain('"slot":"M0900"');
}
