Editors and concurrent changes
==============================

Keep one open draft per session. All editors sharing the session share that draft. Coordinate Save and Cancel at the application level. Outside an explicit draft, `editInput` and `editInputs` attempt an immediate commit. Begin before field changes or temporary previews.

    session.begin();
    const before = session.readInput(ref);
    if (before?.kind !== "section") {
        session.rollback();
        throw new Error("Select an existing registration");
    }
    await session.editInput({ action: "edit", ref, fields: { seats_capacity: seats } });
    const review = session.reviewDraft();

Patch only changed fields. An omitted field keeps its prior value, null clears a nullable value, and an array replaces the whole list. Retain entries that are hidden by filters. Use `editInputs` for related writes that need to become valid together. See [input variants](../../../static/inputs.d.ts). A rename has `action:"rename", ref, to`. A deletion has `action:"delete", ref`. Keep a proposed deletion explicit.

Read `preview()` for before, current, after, pending placements and stale flags. Use `draftReports()` when the proposed graph is coherent. It applies preparation to staged values without publication. Render errors alongside the form if a required reference is missing or the draft is stale. A preview can succeed even if the user lacks authority to commit. The complete review decides.

| Review result   | User action |
|-----------------|-------------|
| null            | Disable Save. There is no pending change. |
| accepted        | Show the changes, score delta when present, and Save. |
| denied          | Show the failed action and resource if available. Preserve work. |
| conflict        | Show affected keys and compare current, captured and proposed values. |
| invalid         | Show the supplied message and let the user correct inputs. |
| personal-score  | Explain the failed personal placement condition. |
| protected-score | Show the first worsening priority and both counts. |

On Save, await `commit()`. A saved result identifies the new root. An unchanged result has no write. Refresh the list through subscriptions. A concurrent edit can still invalidate an accepted local review. While refreshing or submitting, prevent overlapping submissions and edits.

For an open draft after rejection, correct or withdraw the affected entry with `rollback(ref)`, or reconcile with the user before calling `await refresh(ref)`. Refresh retains the entire proposed record, potentially overwriting fields edited by someone else. For a merge, first capture the desired fields, withdraw the stale edit, then reapply only those fields against current data. Resolve rename collisions explicitly. For placement overlaps use `await refreshPlacement()`, examine before-values, and review anew.

When `preview()?.state` is `"outcome-unknown"`, retain that session and retry `commit()`. The library reuses the exact request and operation identifier. Recreating the change in a new draft risks a second write. For Cancel, `rollback()` discards an open draft. A published change requires a new reviewed edit to reverse it. Policy and password operations have separate flows.
