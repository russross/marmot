Connection and collaboration
============================

Use the [startup example](../../index.md) with a modern browser and ES modules. Set the endpoint to `https://marmot.russross.com`. The page can be on a different origin. Browser scripts must be allowed to fetch the module, compile WASM and make streaming requests to the endpoint.

    const controller = new AbortController();
    const session = await connect(endpoint, { signal: controller.signal, remember: localStorage });
    const off = session.subscribe(event => {
        if (event.type === "connection") showConnection(session.connection);
        if (event.type === "update") refreshPolicyAndScopeChoices();
        if (event.type === "draft" || event.type === "stale") renderDraft(session.preview());
    });

Read getters for initial state. `subscribe` observes subsequent events. View watchers deliver an initial value immediately and only notify again when their visible result changes. Replace the visible collection on each callback. Use cursor, filter and selection state keyed by natural keys. Dispose of each watcher and subscription when leaving a screen. Keep the session alive across screens for the same user and term.

A session verifies the snapshot and follows server updates. All listeners see the newly published data when updates arrive. `update.changes` contains diagnostic locations, unsuitable for rebuilding a graph. A change to a tag or faculty availability can affect many other records. Prefer view watchers over incremental patches in the UI. During reconnection retain the last view and mark it as potentially stale. Reevaluate pending changes on recovery.

Sign-in
-------

*   Without storage or credentials, browse anonymously. With `remember` alone, a missing, expired or revoked token leaves an anonymous session. A connection error can reject startup. Retry without discarding stored credentials.
*   Replace the old anonymous session with `await connect(endpoint, {credentials:{account,password},remember:localStorage})` after sign-in. For a dedicated administrator add `actingRole:"college-admin"` inside credentials. Supply user-entered credentials only at submission.
*   A remembered login persists for 90 days from login. Omit storage on shared devices. Any script on the UI origin can read its local storage. Keep secrets out of logs and network traces submitted for support.
*   Use `close()` or abort for teardown. For account changes or sign-out, resolve pending work, call `await session.logout()` on the open session, and clear the old view. This revokes the login shared by its tabs. A failed logout closes locally and may leave the server login valid. Other independent logins survive.

Troubleshooting
---------------

*   If the module loads but connection fails, inspect requests for `marmot_browser_bg.wasm` and the first bulk load. Verify the absolute origin, release, CSP, WASM MIME type and streaming proxy behavior. Avoid serving the app from a file URL.
*   If scopes initially display too little, check `session.account`, `actingRole` and `scope` separately. A faculty session starts in personal scope. A connection can be anonymous even with a stored login.
*   If rows look stale after editing, compare `readInput` with the published view and `preview()`. Verify that a watcher was registered on the replacement session. Use the [draft recovery rules](transactions.md) for lost responses.
*   On an API mismatch, compare the imported `release` with [release.json](../../release.json), then check [changes](../../changes.md) and the exported declarations. Reproduce with the direct module before reporting.
