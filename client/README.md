Marmot client
=============

Use the [browser guide](../deploy/README.md), [local Bun preload](../deploy/skills/marmot-local/SKILL.md) or [hosted MCP guide](../deploy/skills/marmot-mcp/SKILL.md). All consume the [public session API](../spec/api.md).

For development, install the [build tools](../doc/deployment.md#build-and-publish) and run `bun install --cwd client --frozen-lockfile` from the repository root. Run `make -C client check` for type checking and disposable integration tests. Build the browser module with `make -C client browser`. Run `bun client/hosted.ts client/generated/browser/marmot.js http://127.0.0.1:50051 50052` against a disposable local server to exercise Streamable HTTP on /mcp. Use the browser example as a smoke test.
