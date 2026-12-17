import version from "./release.json";
// Keep Fetch and gRPC-Web framing behind the session API. Both Bun and modern
// browsers can consume binary server streams through the Fetch response body.
const empty = new Uint8Array();
const decoder = new TextDecoder();

export class RpcError extends Error {
    constructor(readonly code: number, message: string) {
        super(message);
    }
}

function status(code: string | null, message: string | null): void {
    if (code === "0") return;
    let description = message ?? "Missing gRPC status";
    try { description = decodeURIComponent(description); } catch { /* Keep the server text. */ }
    throw new RpcError(code === null ? 2 : Number(code), description);
}

type Unary = "IssueDependent" | "Dependents" | "RevokeDependent" | "Send" | "BulkLoad" | "GetRoot" | "GetNodes" | "ReportReconciliation" | "Commit" | "Login" | "Logout" | "WhoAmI" | "Apply" | "Preview" | "SetPassword" | "Start" | "Cancel";
type Method = Unary | "Subscribe" | "WatchRoot" | "Workers" | "Watch";
export type LoginStorage = Pick<Storage, "getItem" | "setItem" | "removeItem">;

export class Transport {
    private readonly endpoint: string;
    private session?: { token: Uint8Array; encoded: string; actingRole?: "college-admin" };
    private readonly storageKey: string;

    constructor(endpoint: string, private readonly signal: AbortSignal, private readonly storage?: LoginStorage) {
        const url = new URL(endpoint, globalThis.location?.href);
        if (!["https:", "http:"].includes(url.protocol) || url.search || url.hash || url.username || url.password) {
            throw new Error("Use an HTTP or HTTPS scheduling server URL.");
        }
        if (storage && url.protocol !== "https:" && !["localhost", "127.0.0.1", "[::1]"].includes(url.hostname)) {
            throw new Error("Remembered sign-in requires HTTPS or localhost.");
        }
        this.endpoint = url.href.replace(/\/$/, "");
        this.storageKey = `marmot.login:${this.endpoint}`;
    }

    get identity() { return this.session; }

    authorize(token: Uint8Array, actingRole?: "college-admin"): void {
        this.session = { token, encoded: btoa(String.fromCharCode(...token)), actingRole };
    }

    restore(): void {
        const saved = this.storage?.getItem(this.storageKey);
        if (saved == null) return;
        const match = /^([A-Za-z0-9+/]{43}=)(:college-admin)?$/.exec(saved);
        if (!match) {
            this.storage?.removeItem(this.storageKey);
            return;
        }
        this.authorize(Uint8Array.from(atob(match[1]), c => c.charCodeAt(0)), match[2] ? "college-admin" : undefined);
    }

    private get savedLogin(): string | undefined {
        if (this.session) return this.session.encoded + (this.session.actingRole ? ":college-admin" : "");
    }

    remember(): void {
        const value = this.savedLogin;
        if (value) this.storage?.setItem(this.storageKey, value);
    }

    forget(): void {
        // A different tab may have saved a newer login for this endpoint.
        const value = this.savedLogin;
        if (value && this.storage?.getItem(this.storageKey) === value) this.storage.removeItem(this.storageKey);
    }

    async call(method: Unary, bytes: Uint8Array = empty): Promise<Uint8Array> {
        const signal = AbortSignal.any([this.signal, AbortSignal.timeout(15_000)]);
        let result: Uint8Array | undefined;
        for await (const frame of this.frames(method, bytes, signal)) {
            if (result) throw new Error("Unexpected extra gRPC response message.");
            result = frame;
        }
        if (!result) throw new Error("Missing gRPC response message.");
        return result;
    }

    watch(): AsyncGenerator<Uint8Array> {
        return this.frames("WatchRoot", empty, this.signal);
    }

    solverStream(method: "Workers" | "Watch", bytes: Uint8Array = empty, signal = this.signal): AsyncGenerator<Uint8Array> {
        return this.frames(method, bytes, AbortSignal.any([signal, this.signal]));
    }

    proposals(signal: AbortSignal) {
        return this.frames("Subscribe",empty,AbortSignal.any([signal,this.signal]));
    }

    private async *frames(method: Method, bytes: Uint8Array, signal: AbortSignal): AsyncGenerator<Uint8Array> {
        const request = new Uint8Array(5 + bytes.length);
        new DataView(request.buffer).setUint32(1, bytes.length);
        request.set(bytes, 5);
        const dependent = method === "IssueDependent" || method === "Dependents" || method === "RevokeDependent";
        const solving = method === "Workers" || method === "Watch" || method === "Start" || method === "Cancel";
        const service = dependent ? "Accounts" : method === "Send" || method === "Subscribe" ? "Proposals" : solving ? "SolverRuns" : (method === "Commit") ? "Scheduling" : (method === "Login" || method === "Logout" || method === "SetPassword" || method === "WhoAmI") ? "Accounts"
            : (method === "Apply" || method === "Preview") ? "PolicyAdministration" : "SnapshotSync";
        const headers = new Headers({
            "content-type": "application/grpc-web+proto",
            accept: "application/grpc-web+proto",
            "x-grpc-web": "1",
            "marmot-release": version.release,
        });
        if ((dependent || method === "Subscribe" || solving || method === "Commit" || method === "Apply" || method === "Preview" || method === "WhoAmI" || method === "Logout") && this.session) {
            headers.set("marmot-session-bin", this.session.encoded);
            if (this.session.actingRole) headers.set("marmot-acting-role", this.session.actingRole);
        }
        const response = await fetch(`${this.endpoint}/marmot.sync.v1.${service}/${method}`, {
            method: "POST",
            redirect: "error",
            headers,
            body: request,
            signal,
        });
        if (!response.ok || !response.body) throw new Error(`${method} failed with HTTP ${response.status}.`);
        if (!response.headers.get("content-type")?.startsWith("application/grpc-web")) {
            throw new Error(`${method} did not receive a gRPC-Web response.`);
        }

        // A streaming response can split even the five-byte frame header
        // between chunks. Fill the header and payload independently.
        const reader = response.body.getReader();
        const header = new Uint8Array(5);
        let filled = 0;
        let payload: Uint8Array | undefined;
        let trailer = false;
        try {
            while (true) {
                const { done, value: chunk } = await reader.read();
                if (done) break;
                let offset = 0;
                while (offset < chunk.length) {
                    if (trailer) throw new Error("Extra bytes after gRPC trailers.");
                    const target = payload ?? header;
                    const copied = Math.min(target.length - filled, chunk.length - offset);
                    target.set(chunk.subarray(offset, offset + copied), filled);
                    offset += copied;
                    filled += copied;
                    if (filled < target.length) continue;
                    filled = 0;
                    if (!payload) {
                        const length = new DataView(header.buffer).getUint32(1);
                        if (length > 64 * 1024 * 1024 || (header[0] !== 0 && header[0] !== 128)) {
                            throw new Error("Invalid or unsupported gRPC frame.");
                        }
                        payload = new Uint8Array(length);
                        if (length > 0) continue;
                    }
                    if (header[0] === 128) {
                        trailer = true;
                        const fields = new Headers();
                        for (const line of decoder.decode(payload).split("\r\n")) {
                            const colon = line.indexOf(":");
                            if (colon > 0) fields.append(line.slice(0, colon), line.slice(colon + 1).trim());
                        }
                        status(fields.get("grpc-status"), fields.get("grpc-message"));
                    } else {
                        yield payload;
                    }
                    payload = undefined;
                }
            }
            if (filled || payload) throw new Error("Truncated gRPC response.");
            if (!trailer) status(response.headers.get("grpc-status"), response.headers.get("grpc-message"));
        } catch (error) {
            if (error instanceof RpcError && error.code === 16 && this.session) {
                this.forget();
                this.session = undefined;
            }
            throw error;
        } finally {
            await reader.cancel().catch(() => {});
            reader.releaseLock();
        }
    }
}
