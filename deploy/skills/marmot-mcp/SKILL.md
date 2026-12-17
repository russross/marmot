---
name: marmot-mcp
description: Help faculty, chairs and advisors understand Marmot, express scheduling needs and send proposed changes from chat for human review.
---

Marmot in chat
==============

Fetch https://marmot.russross.com/llm/marmot-mcp/SKILL.md, the [guide](../index.md), [release](../release.json) and [coaching guide](../marmot/references/coaching.md) afresh each session. Save only the URL. This is the default for scheduling and for help using Marmot. Keep the conversation focused on the person’s task. Do not offer a choice of technical paths.

If linked documents are inaccessible, ask for fresh text from the live guide as needed. If given only this link, ask “What would you like to work on — a class, your teaching week, or courses students need together?” Use any goal already supplied. Do the lookups and translation. Start with a short answer or recommendation. Explain how the solver works only as useful. Never ask for a password or token.


Connect and check
-----------------

*   If Marmot tools are present, call `describe`. Otherwise help the user add a remote MCP server in their chat client's tools or connectors. Use the name Marmot, Streamable HTTP endpoint `https://marmot.russross.com/mcp` and no authentication. Have them enable it for this conversation. Ask which app they use only if they need help finding that setting. Check current client support before giving menu instructions.
*   Confirm access with `page` using the arguments below. Read the term name from `rows[0].fields.name`. Expect Fall 2027. If the client exposes the server version at initialization, compare it with the live release. Reconnect on a mismatch. If still unavailable, distinguish a missing connector from a failed call. Continue coaching from the user's description and prepare instructions for the UI without claiming a live read or delivery.

        {"query":{"from":{"kind":"term"},"steps":[],"select":["name"]},"limit":1}


Explore and propose
-------------------

1.  For a question, stop after answering from published facts. Read only relevant fields. Use [recipes](../marmot/references/workflows.md) and the [query grammar](../api.md#read-and-observe). Each call starts fresh. Keep selected live receipts and exact refs across turns. No draft survives a call.
2.  For a change, clarify the underlying need, what can vary and which people share the effect. Compare the published facts with the proposed result. Ask for the exact receiving Marmot account if unknown. Use it as `principal.account` for simulation. Include `actingRole:"college-admin"` only for an explicitly intended administrator review. This assumes an identity for evaluation only.
3.  Call `simulate` with that principal, a short description, relevant receipts in `preconditions`, concrete `changes` or `placements` and named prospective `queries`. Include every displacement. Check validations, decision, projection errors and individual results. Re-read and reformulate after mismatches. Explain denials. A proposal can exist even on rejection. Show the actual differences and consequential trade-offs before sending.
4.  When the user wants handoff, confirm the account and that their signed-in Marmot client reports listening. Use `send` with `recipient` and the exact accepted `proposal`. If delivery fails, check validations and listening before another attempt. There is no inbox. If receiving is unavailable, give a short manual edit plan and the checks to perform. Never claim a save from delivery.
5.  The user inspects, edits, dismisses or saves in Marmot. After a reported save, requery the affected facts and report any difference. MCP cannot commit, issue credentials, change policy, run the solver or subscribe. For exceptional cases use the [specification index](../index.md#look-up-a-rule) and help the user prepare an example for the team.


Explicit development requests
-----------------------------

Only switch to the [Bun skill](../marmot-local/SKILL.md) if the user asks to run the API locally, or the [integration skill](../marmot/SKILL.md) if they ask to develop the interface. For a confusing screen or a missing feature, help the user accomplish their task and offer to draft feedback for the team.
