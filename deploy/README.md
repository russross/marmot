Marmot scheduling API
=====================

Use the [session reference](api.md), [typed declarations](../static/marmot.d.ts), [agent skill](marmot/SKILL.md) and [release identifier](release.json). The endpoint https://marmot.russross.com serves the shared Fall 2027 term. Use an isolated instance for test writes.

    <script type="module">
    import { connect, from } from "https://marmot.russross.com/static/marmot.js"
    const session = await connect("https://marmot.russross.com")
    const query = from("section").eq("department", "Computing")
        .select("code").include("instructors", "name")
    const stop = session.live.watch(query, event => console.log(event))
    addEventListener("pagehide", () => { stop(); session.close() }, {once:true})
    </script>

Use session.describe() to discover traversals. Query and watch accept the same JSON that the typed builder emits. Keep the session alive across operations and retain reviewed objects locally until confirmation.


Query recipes
-------------

Import workflows, timetable and grantGroup from the same module. Inspect session.describe() for the supported actions, workflow expressions and edges. Use timetable(workflows.program(name)) with session.live.watchBatch for a reactive program schedule. Query effective_assignment for displayed placements. Keep raw assignment records available for repair.

For local automation run `bun run client/repl.ts --mcp https://marmot.russross.com` from a built checkout or use --json for newline-delimited requests. Set MARMOT_ACCOUNT and MARMOT_PASSWORD_FILE for authenticated work. Request the administrator role explicitly with MARMOT_ACTING_ROLE=college-admin when appropriate. The hosted browser API requires no local checkout.
