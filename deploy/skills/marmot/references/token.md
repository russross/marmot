Limited access for a local agent
================================

Use the [Bun skill](../../marmot-local/SKILL.md) anonymously for reading or sending proposals. This setup is for a user who wants an agent to act directly. The user controls the parent login. The agent receives only a short-lived dependent credential. It can be reused until it expires or is revoked.


Pick authority together
-----------------------

In an anonymous Bun session, use the exact account name and inspect only its grants.

    const auth = marmot.from("authorization").select("grants")
    const grants = session.live.query(auth).rows[0].fields.grants
    grants.filter(g => g.grantee === account).map(({name, action, scope}) => ({name, action, scope}))

Explain each needed action and scope. For example, editing an existing teaching roster can need just a SectionRoster grant for that department. Choose exact existing grant **names** held by this account. A role, action name or department alone will not work. An administrator account can have no named scheduling grants. If none fit, use handoff or help draft a request for the specific action, resources and scope. See [program authority](../../api.md#program-authority) for how an authorized administrator can grant these separately. Never drop the grant list to get past a denial.


Issue privately
---------------

If the signed-in UI offers dependent access, have the user select those grants, choose a short lifetime and save the token privately. For implementers, the parent calls `await session.dependents.issue(300, names)` for five minutes. Require 1–1800 seconds and 1–256 distinct names for limited access. Omitting the list inherits the parent context. An empty list is invalid. Never display a token in a transcript, log, command argument or source file.

If the control is unavailable, a user who runs Bun can issue one privately. **The user runs the following in a separate private terminal outside the agent session.** Use a fresh directory with the two live files from [setup](../../marmot-local/SKILL.md#open-a-session). Review this example and save as `issue.mjs`. It creates a new owner-only file, keeps this separate parent login alive for five minutes and logs it out on completion. Use an absolute output path in a private directory accessible to the local agent.

    import { writeFile, unlink } from "node:fs/promises"
    import { connect, release } from "./marmot.js"
    const site = "https://marmot.russross.com"
    const [account, file, ...names] = Bun.argv.slice(2)
    if (!account || !file || !names.length) throw Error("Supply account, file and grant names")
    const response = await fetch(site + "/llm/release.json", {cache: "no-store"})
    if (!response.ok || (await response.json()).release !== release) throw Error("Refresh both files")
    const password = await Bun.stdin.text()
    const parent = await connect(site, {credentials: {account, password}})
    try {
        const token = await parent.dependents.issue(300, names)
        await writeFile(file, token, {flag: "wx", mode: 0o600})
        try {
            console.log("Limited access ready. Press Ctrl-C here to end it early.")
            await new Promise(resolve => {
                const timer = setTimeout(resolve, 300000)
                process.once("SIGINT", () => { clearTimeout(timer); resolve() })
            })
        } finally {
            await unlink(file)
        }
    } finally {
        await parent.logout()
    }

In Bash, replace the three quoted placeholders. Add additional quoted grant names only as needed. Type the password at the hidden prompt. Share only the file path with the agent.

    ( set +x; IFS= read -rs -p 'Marmot password: ' password && printf '%s' "$password" ) |
        bun issue.mjs 'ACCOUNT' '/PRIVATE/PATH/child' 'GRANT NAME'


Use and end access
------------------

The agent opens a fresh session from its own working directory with `MARMOT_CHILD_FILE='/PRIVATE/PATH/child' bun --preload ./preload.mjs --interactive`. Verify the expected account and permissions. Never use `remember`. A limited child cannot invoke administrator mode, administer policy, run solvers, manage credentials or issue another child. Changes in restrictions, grants or parent status still apply.

From the issuing login, use `await session.dependents.list()` to inspect ids, restrictions, grant names and expiration. Revoke the selected child with `await session.dependents.revoke(id)`. Logging out the parent ends all its children. Closing a client alone leaves login state on the server. For the private helper, finish the agent's work before stopping it. Check for a leftover file after interruption and delete it. Never assume deleting a file revokes access. See [dependent sessions](../../authorization.md#dependent-sessions).
