Marmot scheduling API
=====================

Use the [session reference](api.md), [typed declarations](../static/marmot.d.ts), [UI integration skill](marmot/SKILL.md) and [release identifier](release.json). The endpoint https://marmot.russross.com serves the shared Fall 2027 term. Use an isolated instance for test writes.

Use [direct local access](marmot-local/SKILL.md) for an agent running Bun. For hosted chats, connect to `https://marmot.russross.com/mcp` and follow the [assisted scheduling skill](marmot-mcp/SKILL.md). A hosted agent can send proposals to a listening browser. Only the receiving user can approve them in that workflow.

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

For a fresh UI integration, start with one anonymous session and a live query. Load the JavaScript and adjacent WASM from the same release. Keep one session per signed-in user. Use the declarations for exact signatures and the runtime catalog for valid relationships. Stage changes in the draft, show the complete review and require explicit approval before saving.
