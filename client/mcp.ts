import { release } from "./index";
import type { Request } from "./agent";

const query = {
    type: "object",
    required: ["from", "steps"],
    properties: {
        from: {
            type: "object",
            required: ["kind"],
            properties: {
                kind: { type: "string" },
                key: { type: "string" },
                department: { type: "string" },
                program: { type: "string" },
            },
        },
        steps: {
            type: "array",
            items: { type: "object" },
            description:
                "Use {via:edge}, {where:{field,eq|lt|le|gt|ge:value}}, {prefix:{field,value}}, {exists:edge,other:selection} or {op:union|intersect|difference,other:selection}.",
        },
        select: { type: "array", items: { type: "string" } },
        include: { type: "object", additionalProperties: { type: "array", items: { type: "string" } } },
        count: { type: "boolean" },
    },
};
const specs: Record<Request["op"], [string, string?]> = {
    describe: ["Get record fields, relationships, input kinds and permission actions."],
    query: ["Select records from the live or draft graph.", "query draft?"],
    batch: ["Evaluate named expressions at the same revision.", "queries draft?"],
    page: ["Return a bounded result and next cursor.", "query limit cursor? draft?"],
    explain: ["Test a relationship and get contributing curriculum groups.", "from via to draft?"],
    watchBatch: ["Subscribe to a batch of named queries.", "queries draft?"],
    watch: ["Subscribe to a query. Use poll to fetch changes.", "query draft?"],
    poll: ["Read the latest watch result.", "handle"],
    unwatch: ["Stop a subscription.", "handle"],
    check: ["Check an array of {action,ref} requests.", "requests"],
    stage: [
        "Stage input changes locally. Use add/edit with ref and fields, rename with ref and to, delete with ref, or link/unlink with ref, via instructors and to.",
        "changes",
    ],
    review: ["Review the draft. Preserve the returned handle for commit or discard."],
    refresh: ["Accept updated before-values while keeping desired values."],
    state: ["Inspect the staged records."],
    policy: ["Review a separate policy transaction. Retain its handle.", "changes"],
    commit: ["Publish the authorized reviewed transaction. Requires the exact review handle.", "handle"],
    discard: ["Withdraw the current review and draft.", "handle"],
    score: ["Inspect penalties and score levels."],
    destinations: ["Get trial destinations for a physical meeting.", "meeting"],
    placement: ["Review explicit placement edits with section, slot and optional room.", "edits initialize?"],
    adopt: ["Stage an accepted placement proposal locally. Review again before publishing.", "handle"],
    workers: ["List solver workers and limits."],
    solve: ["Start a run with worker, source, optional sections and settings.", "request"],
    status: ["Read current solver status, coverage and candidate.", "run"],
    cancel: ["Request graceful solver cancellation.", "run"],
};
const schema: Record<string, object> = {
    query,
    queries: { type: "object", additionalProperties: query },
    draft: { type: "boolean" },
    initialize: { type: "boolean" },
    limit: { type: "integer", minimum: 1, maximum: 1000 },
};
for (const k of ["edits", "changes", "requests"]) schema[k] = { type: "array", items: { type: "object" } };
for (const k of ["from", "to", "request"]) schema[k] = { type: "object" };
const tools = Object.entries(specs).map(([name, [description, args]]) => {
    const keys = args?.split(" ") ?? [];
    const properties = Object.fromEntries(
        keys.map((raw) => {
            const k = raw.replace("?", "");
            return [k, schema[k] ?? { type: "string" }];
        }),
    );
    return {
        name,
        description,
        inputSchema: {
            type: "object",
            properties,
            required: keys.filter((k) => !k.endsWith("?")),
            additionalProperties: false,
        },
    };
});

type Message = {
    jsonrpc: string;
    id?: string | number;
    method: string;
    params?: { protocolVersion?: string; name?: string; arguments?: Record<string, unknown> };
};
export async function rpc(line: string, run: (request: Request) => Promise<unknown>) {
    let msg: Message;
    try {
        msg = JSON.parse(line);
    } catch {
        return { jsonrpc: "2.0", id: null, error: { code: -32700, message: "Invalid JSON" } };
    }
    const base = { jsonrpc: "2.0", id: msg?.id ?? null };
    if (msg?.jsonrpc !== "2.0" || typeof msg.method !== "string")
        return { ...base, error: { code: -32600, message: "Invalid request" } };
    if (msg.id === undefined) return;
    switch (msg.method) {
        case "initialize": {
            const requested = msg.params?.protocolVersion ?? "";
            return {
                ...base,
                result: {
                    protocolVersion: ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"].includes(requested)
                        ? requested
                        : "2025-11-25",
                    capabilities: { tools: {} },
                    serverInfo: { name: "marmot", version: release },
                },
            };
        }
        case "ping":
            return { ...base, result: {} };
        case "tools/list":
            return { ...base, result: { tools } };
        case "tools/call": {
            const tool = tools.find((t) => t.name === msg.params?.name);
            const args = msg.params?.arguments ?? {};
            if (
                !tool ||
                tool.inputSchema.required.some((k) => !Object.hasOwn(args, k)) ||
                Object.keys(args).some((k) => !Object.hasOwn(tool.inputSchema.properties, k))
            )
                return { ...base, error: { code: -32602, message: "Unknown tool or invalid arguments" } };
            try {
                const value = await run({ ...args, op: tool.name, id: crypto.randomUUID() } as Request);
                return { ...base, result: { content: [{ type: "text", text: JSON.stringify(value ?? null) }] } };
            } catch (error) {
                return { ...base, result: { isError: true, content: [{ type: "text", text: String(error) }] } };
            }
        }
        default:
            return { ...base, error: { code: -32601, message: "Unknown method" } };
    }
}
