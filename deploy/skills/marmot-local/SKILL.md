---
name: marmot-local
description: Work directly with the Marmot timetable in a local Bun process, including delegated scheduling edits and browser handoff.
---

Use the [API](../api.md), [declarations](../../static/marmot.d.ts) and [relationship examples](../marmot/references/workflows.md). The shared server contains real Fall 2027 data. Keep test writes on isolated instances.

Direct local access with Bun
----------------------------

For an agent that can run Bun, download the two runtime files together into a fresh working directory. The declarations linked above describe the API. No Marmot checkout or build is needed.

    curl -fsS https://marmot.russross.com/static/marmot.js -o marmot.js &&
    curl -fsS https://marmot.russross.com/static/marmot_browser_bg.wasm -o marmot_browser_bg.wasm

Save the following as `preload.ts` beside the files. This opens an anonymous session.

    import * as marmot from "./marmot.js"
    const endpoint = "https://marmot.russross.com"
    const response = await fetch(endpoint + "/llm/release.json")
    if (!response.ok || (await response.json()).release !== marmot.release)
        throw Error("Check the endpoint and refresh both Marmot files")
    const session = await marmot.connect(endpoint)
    Object.assign(globalThis, { marmot, session })

Run `bun --preload ./preload.ts --interactive`. Use `session.describe()` to discover available queries. For example, evaluate `session.live.query(marmot.from("section").count())`. Call `session.close()` before exiting. For scripted batches import the same module directly and close the session in a finally block.


Scheduling edits
----------------

When a dependent credential is available in a private file, use `marmot.connect(endpoint, {credentials:{dependent:(await Bun.file(path).text()).trim()}})`. Keep the token out of chat, source, history and logged output. The session inherits its acting context. Check authority through the actual review.

Keep selected live receipts across turns. Resolve shared listings to physical keys. Use `session.proposals.simulate` for prospective changes or stage a local draft and call `session.proposals.export(receipts, description)`. Inspect the decision and changes. On stale assumptions requery and reformulate.

For handoff, have the recipient enable listening and send the exact proposal with `session.proposals.send(account,proposal)`. Report delivery separately from publication. For authorized direct edits, use the ordinary draft review and commit API. Preserve the original review for retry if the outcome is unknown.
