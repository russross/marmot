---
name: marmot-mcp
description: Explore the Fall 2027 timetable through remote Marmot MCP tools and send scheduling proposals to a user's browser for approval.
---

Marmot assisted scheduling
==========================

Use the remote MCP connection at `https://marmot.russross.com/mcp`. The service reads anonymously. Never request credentials. Each call starts with the published timetable. No draft persists between tools.

1.  Call `describe` for fields, links, actions and named selections. Follow the [query syntax](../api.md#read-and-observe) and [relationship examples](../marmot/references/workflows.md). Use `batch` for named selections and `page` for bounded reads. Keep receipts for the assumptions behind the requested edit.
2.  Distinguish allowed room choices from actual placements. Resolve memberships to distinct physical meetings and identify shared effects. Preserve the slot on a room-only move. Include every explicit displacement.
3.  Use `simulate` with the recipient's exact account as principal, relevant preconditions, concrete changes or placements and optional prospective queries. Ask which account to use if unspecified. Request college-admin only when intended. On mismatch inspect changed results and reformulate. Report denied operations and unexpected effects.
4.  When the user requests handoff and enables receiving, call `send` with the recipient and the exact returned proposal. If delivery fails, check listening status with the user. Delivery only puts changes up for review. The user saves or dismisses them in Marmot.
