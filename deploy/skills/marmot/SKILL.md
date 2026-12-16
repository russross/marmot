---
name: marmot
description: Build, debug and maintain browser or terminal clients for the Marmot university scheduling service. Use for CSET timetable integration, scheduling data, permissions, collaborative edits, placement feedback and solver workflows.
---

Marmot client development
=========================

Fetch https://marmot.russross.com/llm/marmot/SKILL.md afresh for each task. Resolve relative links against the URL of the document containing them. Fetch references only as needed. Never mirror, install, vendor or persist this skill or its references. Store just the pointer and the UI's integrated release identifier. If these resources are unavailable, report which contract could not be checked.

Compare [release.json](../release.json) with the UI's recorded release. Read [changes](../changes.md) for intervening updates. Check the deployed [declarations](../../static/marmot.d.ts) and [API reference](../api.md) before choosing calls. The service provides the [JS module](../../static/marmot.js) and loads its own WASM. A snapshot root identifies term data. Use the release for software compatibility.

For first integration, follow [setup](../index.md) and the [screen checklist](references/integration.md). For subsequent tasks, select the relevant references.

| Task                                           | Reference |
|------------------------------------------------|-----------|
| Login, session lifetime, synchronization, errors | [Sessions](references/sessions.md) |
| Roles, action names, delegation, submission     | [Authorization](references/authorization.md) |
| Typed reads, natural keys, record ownership     | [Data model](references/model.md) |
| Drafts, stale writes, rollback, retries         | [Transactions](references/transactions.md) |
| Courses, offerings, historical demand, lints    | [Planning](references/planning.md) |
| Workload, people and ranked preferences         | [Faculty](references/faculty.md) |
| Registrations, cross-lists, attendance, SI      | [Meetings](references/meetings.md) |
| Bell patterns, eligibility, facilities          | [Rooms and times](references/facilities.md) |
| Program conflict groups and matching            | [Curriculum](references/curriculum.md) |
| Grid moves, scores, displacements and errors    | [Placement](references/placement.md) |
| Engines, partial results, cancellation          | [Solving](references/solving.md) |

Use the public API only. The shared term carries real edits. During development, default to reads and explicitly opened drafts followed by rollback. Never submit a test edit, change policy, provision credentials or start a solver on the shared service merely to exercise a control. Ask the operator for an isolated rehearsal when a test requires committed changes. Do not put passwords, tokens or private scheduling data in fixtures or issue reports.

Use the section roster for teaching, the membership for participation, the physical meeting for placement, and the reviewed transaction for Save. Preserve fields your UI cannot edit. Provide an accurate read-only view of uncommon cases and identify the REPL fallback. Record unresolved semantics with the user gesture, expected outcome and current API result. Do not implement a parallel scorer, permission system or persistent schedule in the UI.
