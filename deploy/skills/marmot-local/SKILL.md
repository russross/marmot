---
name: marmot-local
description: Use Marmot from Bun for live timetable analysis, proposal handoff and carefully scoped direct scheduling edits.
---

Marmot on a local machine
=========================

At each start fetch https://marmot.russross.com/llm/marmot-local/SKILL.md, the [guide](../index.md), [release](../release.json) and [coaching guide](../marmot/references/coaching.md) afresh. Bookmark URLs only. Ask what the user wants to find out or change if given only this link. Do the setup and analysis yourself where possible. For ordinary scheduling and help using the interface use the [MCP skill](../marmot-mcp/SKILL.md). Only use the [browser skill](../marmot/SKILL.md) for developing the interface.

Start anonymously. You can read the timetable, simulate as a proposed recipient and send a proposal to their browser without credentials. Prefer this even for power users. Use simulation or a local draft to try changes against the live Fall 2027 timetable. Save only scheduling changes the user has authorized for publication.


Open a session
--------------

Check `bun --version` and `curl --version`. If Bun is missing, help the user install it using the current instructions for their OS or offer MCP. No Marmot checkout or build is needed. Run these commands in a shell and retain the working directory for this session only.

    umask 077
    work=$(mktemp -d) && cd "$work" &&
    curl -fsS https://marmot.russross.com/static/marmot.js -o marmot.js &&
    curl -fsS https://marmot.russross.com/static/marmot_browser_bg.wasm -o marmot_browser_bg.wasm &&
    pwd

Stop on a failed download. Save this as `preload.mjs` alongside both files. Leave `MARMOT_CHILD_FILE` unset for anonymous work. Only set it to a private file path for explicitly delegated work.

    import * as marmot from "./marmot.js"
    const endpoint = "https://marmot.russross.com"
    const response = await fetch(endpoint + "/llm/release.json", {cache: "no-store"})
    if (!response.ok || (await response.json()).release !== marmot.release)
        throw Error("Refresh the skill and both Marmot files together")
    const path = Bun.env.MARMOT_CHILD_FILE
    const credentials = path ? {dependent: (await Bun.file(path).text()).trim()} : undefined
    const session = await marmot.connect(endpoint, {credentials})
    Object.assign(globalThis, { marmot, session })

Run `bun --preload ./preload.mjs --interactive`. Check `session.connection.phase`, `session.account`, `session.actingRole` and `session.live.query(marmot.from("term").select("name")).rows` before continuing. Inspect `session.describe()`, the live [declarations](../../static/marmot.d.ts), [API](../api.md) and [recipes](../marmot/references/workflows.md). For scripts, use the same initialization and close in a finally block after resolving any pending write.

Keep one session alive. Recheck the release on reconnect. On upgrade-required, preserve any unresolved write for recovery, then restart from fresh files and consult [changes](../changes.md). Never mix releases or keep a runtime mirror.


Monitor and hand off
--------------------

1.  Use `session.subscribe` to notice connection, update and stale events. Watch affected queries with `session.live.watch` or `watchBatch`. Retain relevant live receipts. Compare published and prospective results, including effects outside the requested scope. Explain the choices using the coaching guide.
2.  For anonymous handoff use `session.proposals.simulate({principal:{account},preconditions,changes,queries})` with the exact receiving account. Request administrator context only if intended. For a delegated draft use `session.proposals.export(preconditions, description)`. Check validations, decision, actual edits, errors and effects. Reformulate stale proposals. Never infer permission from a simulation as someone else.
3.  With the user's agreement and their signed-in client listening, call `await session.proposals.send(account, result.proposal)` for the exact accepted result. False means no delivery. True means routed. The user inspects and saves in Marmot. Verify the result through live queries. If no receiver is available, provide a manual plan. Never silently switch to direct publication.


Direct edits by request
-----------------------

*   Agree on scope and follow [limited access setup](../marmot/references/token.md). Use the narrowest grants for the shortest practical time. Never take the user's password, remembered session or unrestricted identity. If access is insufficient, stay with proposals or ask an administrator for a narrower grant.
*   Use `session.check` and review under the actual child session. Stage only resolved changes. For moves use [placement review](../api.md#placement-and-solving). Inspect every before and after value, displacement, affected meeting, diagnostic and score change. Revalidate relevant receipts with `session.live.validate` before saving. Reconsider changes on stale or unavailable reads. These checks do not lock the data.
*   Keep `const review = session.draft.review()`. Commit only an accepted batch the user authorized for direct saving. Re-review edits or updates and surface changed consequences. Use `await session.draft.commit(review)`. For an unknown outcome keep the process alive and retry only with the original object. If recovery is blocked, stop and coordinate with an administrator. Never submit a replacement blindly.
*   Verify saved status, returned root and current affected records. Report what changed and any remaining issue. Stop watchers, call `session.close()`, have the parent revoke access, and remove temporary credentials and runtime files created for this session.
