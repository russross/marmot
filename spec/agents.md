Agent access
============

Interaction model
-----------------

Support three consumers of the same semantic client API. The browser UI and local agent each own a session. The hosted MCP service shares a verified snapshot across independent calls. Keep queries, traversal, scoring, draft operations and review in the client library. The agent chooses how to compose them. The scheduling server remains the authority for publication and access.

The UI supports anonymous observation and authenticated editing. A browser test page is only a development aid. Use the full public client directly in Bun.


Public entry points
-------------------

Use `/llm/` as the shared handout URL. Serve the same short routing instructions at `/llms.txt` and redirect `/llm` to `/llm/`. Default to hosted MCP for ordinary scheduling, UI help and an unspecified goal. A bare handout URL prompts one question about the schedule. Reserve Bun and UI integration for explicit local API and interface development requests or their dedicated skill URLs. Missing MCP access calls for connection help and continued coaching. Never present a technical routing menu to ordinary users. Keep setup and technical details in the three individually usable skills and the [guide](https://marmot.russross.com/llm/index.md). A single URL must let an agent discover the current instructions, select a route from the user's goal, verify access and start useful work. Fetch live documents on each start even without an API release change. Use direct browser imports or temporary matching Bun assets. Link to the applicable specifications from the same deployment. Generate public references from the authoritative specifications, excluding repository-only links and private operational materials.

Share coaching across routes. Start from an observed problem, identify the criterion and its scope, distinguish hard limits from ranked wishes, compare feasible alternatives and explain the effects before saving. Preserve flexibility where the user permits it. Help users describe unsupported cases to administrators and developers. UI guidance should distinguish presentation choices from data semantics and surface consequential exceptions.

Start agents anonymously and prefer [browser review](workflows.md#receiving-proposals). For authorized direct scheduling changes, guide users through issuing and revoking a time-limited child restricted to existing named grants. Never require an agent to handle the parent credential. Inspect draft effects and monitor publication separately from delivery.


Local agent
-----------

The setup skill obtains the matching JS and WASM directly from the deployment. Use the published TypeScript declarations for discovery alongside the runtime catalog. A small Bun preload can import the module, open one session and expose both to an interactive Bun process. Scripts can import the same module directly. No checkout, local Rust build or separate Marmot command language is required. Follow the [release check](server.md#client-release-check) at startup and reconnect.

Expose the entire public API, including subscriptions, direct commits and proposal delivery. A user may give the agent a [dependent session](authorization.md#dependent-sessions), review its proposal in the browser or let it commit within its authority. Proposal reception is available through the ordinary API. No special local workflow for coordinating independent agents is required.

Keep the session alive across operations. Preserve the review and original request after an uncertain commit. Use ordinary TypeScript control flow to batch operations.


Hosted MCP
----------

Run a separate unprivileged process on ocean alongside the scheduling service. Use the same deployed client and ordinary anonymous synchronization. Keep a verified term cache and its read indexes warm. Serialize calls initially. Evaluate a call against one verified snapshot, including all its preconditions and prospective reads. Discard its principal, draft, handles and results on success, failure or cancellation. A later call supplies everything it needs. Never retain a draft during a conversation.

Expose model discovery, semantic reads, [read receipts](queries.md#read-receipts), validation, speculative scheduling edits and delivery of [proposals](transactions.md#proposal-transfer). Accept a claimed account and acting role for local evaluation of current grants. Report which identity was assumed. Keep that identity separate from login. No scheduling credentials, database access, commits, policy administration, solver control or user subscriptions are needed by this process.

Allow an agent to inspect the prospective graph with the same queries used for exploration. Return independent precondition results and available diagnostics together. A failed precondition blocks ordinary staging. The agent can inspect changes and submit a revised batch. Hand off the resolved proposal to an account through [server routing](server.md#proposal-routing). Delivery conveys no decision by the receiving user.
