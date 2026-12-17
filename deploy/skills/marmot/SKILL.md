---
name: marmot
description: Develop the Marmot browser interface from a mockup, integrate live timetable data and implement review of edits and agent proposals.
---

Marmot UI development
=====================

Start each session from https://marmot.russross.com/llm/marmot/SKILL.md and fetch the live [guide](../index.md) and [release](../release.json). Keep URLs instead of local copies. Use this skill for developing the interface. If given this developer link alone, ask what screen the person is working on. For scheduling or help using a screen follow the [chat skill](../marmot-mcp/SKILL.md). For direct local API scripting follow the [Bun skill](../marmot-local/SKILL.md).


Every open UI instance must automatically show committed changes that affect its view, including saves from other sessions. Render published data from `session.live.watch` or `session.live.watchBatch` throughout the view’s lifetime. These subscriptions deliver the initial result and replacements as the client verifies published changes through anti-entropy. During reconnect, keep the last verified result visible with a reconnecting indicator.


Work with the designer
----------------------

Ask for one screen or user decision if none was supplied. Inspect the mockup or existing UI and read the [screen walkthrough](references/ui.md) and [coaching guide](references/coaching.md). Explain in the designer's terms what can stay, which real case breaks the design, and the smallest change that handles it. Sketch the resulting interaction in everyday language. Handle the code and verification yourself.

For example, keep a single class card for a simple section. If a lab belongs to two sections, show both names on one movable lab. Before a drag takes effect show who else moves. Ask about a UX trade-off only when the choice affects the user's decision. Keep unsupported values readable and bring missing capabilities to the team with a concrete example.


Connect one complete workflow
-----------------------------

1.  Run the [first browser read](../index.md#first-browser-read). Import the live module directly. Check the [declarations](../../static/marmot.d.ts), [API](../api.md), `session.describe()` and [query recipes](references/workflows.md). Check [changes](../changes.md) on upgrades. [Prompt for a reload](references/ui.md#prompt-for-a-reload) on a release mismatch, including during initial connection. Protect unsaved work and unresolved saves. Use the live Fall 2027 site and exercise editing and review in a local draft. Save only scheduling changes the user has authorized for publication.
2.  Show one live selection with its loading, empty, unavailable and reconnecting states. Keep returned refs. Watch the same selection as the user edits. Distinguish published facts from the single local draft. Use current permissions to explain controls.
3.  Preview the whole change including effects outside the screen. Handle concurrent edits, cancellation and explicit Save. Walk through the [proposal receiver](references/ui.md#review-an-incoming-proposal) early so both chat and local agents can hand off to a person. Keep delegated access separate.
4.  Verify [live updates across two sessions](references/ui.md#verify-live-updates), including recovery after a disconnect. Report what the designer can now try, any unsupported control and the next decision in their terms. Never treat a mockup value as permission, a business rule or live data.
