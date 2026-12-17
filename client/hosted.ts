// Stateless Streamable HTTP. Only the anonymous, synchronized session survives a call.
import { pathToFileURL } from "node:url";
import type { Expression, Proposal, ReadRequest, Receipt, Session, SimulationRequest } from "./index";

const object = { type: "object" };
const string = { type: "string" };
const query = {
    type: "object",
    required: ["from", "steps"],
    properties: {
        from: {
            ...object,
            required: ["kind"],
            properties: { kind: string, key: string, department: string, program: string },
        },
        steps: {
            type: "array",
            items: object,
            description: "via, where, prefix, exists, union, intersect or difference",
        },
        select: { type: "array", items: string },
        include: object,
        count: { type: "boolean" },
    },
};
const receipts = { type: "array", items: object };
function tool(
    name: string,
    description: string,
    properties: Record<string, object>,
    required: string[] = [],
    readOnlyHint = true,
) {
    return {
        name,
        description,
        inputSchema: { type: "object", properties, required, additionalProperties: false },
        annotations: { readOnlyHint },
    };
}
const tools = [
    tool("describe", "Discover Marmot record kinds, relationships, actions and workflows.", {}),
    tool(
        "batch",
        "Run named published queries at one root. Preserve selected receipts as preconditions.",
        { queries: { ...object, additionalProperties: query } },
        ["queries"],
    ),
    tool(
        "page",
        "Read a bounded page with a receipt covering the whole selection.",
        { query, limit: { type: "integer", minimum: 1, maximum: 1000 }, cursor: string },
        ["query", "limit"],
    ),
    tool(
        "read",
        "Read query, explain, destinations, score or check as an explicit principal.",
        { request: { ...object, required: ["op"] } },
        ["request"],
    ),
    tool("validate", "Replay published reads. Review mismatches before proceeding.", { receipts }, ["receipts"]),
    tool(
        "simulate",
        "Evaluate a complete scheduling draft. Supply principal, concrete changes and preconditions. Inspect proposal and prospective results.",
        {
            principal: { ...object, properties: { account: string, actingRole: string }, required: ["account"] },
            description: string,
            preconditions: receipts,
            changes: { type: "array", items: object },
            placements: { type: "array", items: object },
            initialize: { type: "boolean" },
            queries: { ...object, additionalProperties: query },
        },
        ["principal"],
    ),
    tool(
        "send",
        "Send the exact proposal from simulate to a listening account for human review. Delivery never commits.",
        { recipient: string, proposal: object },
        ["recipient", "proposal"],
        false,
    ),
];

type Args = Record<string, unknown>;
function record(value: unknown): value is Args {
    return !!value && typeof value === "object" && !Array.isArray(value);
}
async function call(session: Session, name: string, args: Args) {
    if (session.connection.phase !== "ready") throw Error("Snapshot unavailable");
    const live = session.live;
    switch (name) {
        case "describe":
            return session.describe();
        case "batch":
            return live.batch(args.queries as Record<string, Expression>);
        case "page":
            return live.page(args.query as Expression, Number(args.limit), args.cursor as string | undefined);
        case "read":
            return live.read(args.request as ReadRequest);
        case "validate":
            return live.validate(args.receipts as Receipt[]);
        case "simulate":
            return session.proposals.simulate(args as SimulationRequest);
        case "send": {
            const proposal = args.proposal as Proposal;
            const review = session.proposals.inspect(proposal);
            if (!review.decision) return { delivered: false, validations: review.validations };
            return { delivered: await session.proposals.send(String(args.recipient), proposal) };
        }
        default:
            throw Error("Unknown tool");
    }
}
const protocols = ["2025-11-25", "2025-06-18", "2025-03-26"];
export function serve(session: Session, port: number, origin: string, release: string) {
    if (session.account) throw Error("Hosted MCP requires anonymous access");
    let pending = Promise.resolve();
    let waiting = 0;
    return Bun.serve({
        hostname: "127.0.0.1",
        port,
        maxRequestBodySize: 1024 * 1024,
        async fetch(req) {
            if (new URL(req.url).pathname !== "/mcp") return new Response(null, { status: 404 });
            const source = req.headers.get("origin");
            if (source && source !== origin) return new Response(null, { status: 403 });
            if (req.method !== "POST") return new Response(null, { status: 405, headers: { Allow: "POST" } });
            const protocol = req.headers.get("mcp-protocol-version");
            if (protocol && !protocols.includes(protocol)) return new Response(null, { status: 400 });
            if (!req.headers.get("content-type")?.startsWith("application/json"))
                return new Response(null, { status: 415 });
            const message: unknown = await req.json().catch(() => null);
            if (!record(message) || message.jsonrpc !== "2.0" || typeof message.method !== "string")
                return Response.json(
                    { jsonrpc: "2.0", id: null, error: { code: -32600, message: "Invalid request" } },
                    { status: 400 },
                );
            const { id, method, params } = message;
            if (id === undefined) return new Response(null, { status: 202 });
            const result = (result: unknown) => Response.json({ jsonrpc: "2.0", id, result });
            const fail = (code: number, message: string) =>
                Response.json({ jsonrpc: "2.0", id, error: { code, message } });
            if (method === "initialize") {
                const version = record(params) ? String(params.protocolVersion) : "";
                return result({
                    protocolVersion: protocols.includes(version) ? version : protocols[0],
                    capabilities: { tools: {} },
                    serverInfo: { name: "marmot", version: release },
                    instructions:
                        "Start with describe. Read published data, simulate edits and send proposals for manual review. No direct writes.",
                });
            }
            if (method === "ping") return result({});
            if (method === "tools/list") return result({ tools });
            if (method !== "tools/call") return fail(-32601, "Unknown method");
            if (!record(params) || typeof params.name !== "string") return fail(-32602, "Missing tool");
            const args = params.arguments ?? {};
            const spec = tools.find((t) => t.name === params.name);
            if (!spec || !record(args) || spec.inputSchema.required.some((k) => !Object.hasOwn(args, k)))
                return fail(-32602, "Invalid tool or arguments");
            if (waiting >= 16) return new Response(null, { status: 429 });
            waiting++;
            const operation = pending.then(async () => {
                req.signal.throwIfAborted();
                const text = JSON.stringify(await call(session, spec.name, args));
                if (text.length > 524288) throw Error("Project fewer fields or request a smaller page");
                return result({ content: [{ type: "text", text }] });
            });
            pending = operation.then(
                () => {},
                () => {},
            );
            try {
                return await operation;
            } catch (error) {
                return result({ isError: true, content: [{ type: "text", text: String(error).slice(0, 2048) }] });
            } finally {
                waiting--;
            }
        },
    });
}

if (import.meta.main) {
    const [bundle, endpoint, port = "50052"] = Bun.argv.slice(2);
    const api: typeof import("./index") = await import(pathToFileURL(bundle).href);
    const session = await api.connect(endpoint);
    serve(session, Number(port), Bun.env.MARMOT_ORIGIN ?? new URL(endpoint).origin, api.release);
    console.error("Marmot MCP", api.release, port);
}
