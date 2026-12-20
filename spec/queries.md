Query execution
===============

See the [public API](api.md) for the expression grammar and [relationships](relationships.md) for edge semantics. Each selection starts with one kind and optionally an exact identity. Evaluate steps left to right. Every step yields a set of one kind. Set combinations reject unlike kinds even for empty inputs. Equality tests compare JSON values structurally. Prefix tests are case-sensitive. Order distinct results deterministically by serialized natural identity. Project after selection. Included edges preserve the parent and contain arrays of projected rows. Derived rows cannot be written. Use synchronized composite keys for diagnostics and conflict rows. Violation references use a content digest and duplicate index. See [read receipts](#read-receipts).

Query execution is synchronous against one verified root. Published results have null revision. A local revision identifies draft projections within a session. Cache graph construction by view version. Do not share mutable result records with the index. Query authored preferences and anti-conflicts separately from their effective counterparts.

Capture the expression on subscription and emit the initial result immediately. Reevaluate after synchronized changes and relevant draft events. Suppress equal projected results, even when unrelated data changes the root. A rename removes an old identity and adds a new one. Missing valid keys return empty results. Projection failure is an unavailable event. Recovery delivers a replacement. Closing the session clears subscriptions.


Selection and delivery
----------------------

Rust executes selections, traversal, comparisons and projection for native callers and WASM. The session builds one immutable index per view version from the same verified records and calculated reports. The TypeScript builder serializes directly into the JSON expression consumed by this evaluator. Validate traversals against the catalog even for an empty set.

*   Compare scalar fields with lt, le, gt or ge using numeric or lexical order. Null never passes ordered comparison. Test null explicitly with eq.
*   An exists step keeps sources with at least one target in a supplied selection of the relation's destination kind. A count is the number of distinct selected roots before projection. Return one numeric row including for zero.
*   A named batch returns one row containing a map from names to result arrays at one root and revision. A batch watch emits the complete map once for each observed result change.
*   Page size is 1 through 1000. Bind the cursor to the expression, root and revision. Reject a cursor from another evaluation base. Pages bound response size. The local evaluator can materialize all matching rows before slicing.
*   Expose workloads, lints, effective assignments, effective preferences, effective anti-conflicts and violations as ordinary result kinds. Preserve violation multiplicity.


Read receipts
-------------

A read receipt contains a replayable request and a versioned digest. Return the receipt alongside the result. The caller chooses which receipts to carry forward. A named batch produces independent receipts at one snapshot. Validate all supplied receipts together against a single verified view. Report each match, mismatch or unavailable read independently. Return the current result and replacement receipt for a mismatch. Never treat an unavailable read as an empty result.

Compute SHA-256 in the shared Rust evaluator over a distinct Marmot read domain, format and semantics version, term identity, canonical request including explicit evaluation context, and canonical projected result. Frame components unambiguously. Order object keys deterministically, preserve typed values and meaningful array order, and use the same result equality as subscriptions. Exclude transport identifiers, root, draft revision, cursor and application release. Version incompatible changes to these semantics. A receipt detects change and supplies no authority.

Cover selection, count, relationship evidence, explicit permission checks, score and destination reads. A count protects only the count. A projected selection protects identities, selected fields and included rows, including additions and removals. A page reports the complete underlying query's digest while its cursor remains bound to the exact evaluation base. Only published reads are portable preconditions. Local draft comparisons remain local.

Replace snapshot-local ordinal identity in portable reads and subscription comparisons. Give derived records deterministic semantic keys where possible. For intrinsically unkeyed results compare a multiset of projected values, retaining duplicates even within included relations. Never replay a local ordinal as an identity at a different root. Inserting an unrelated violation must leave a selection of unchanged violations equal.


Section footnotes
-----------------

The derived `section.footnotes` edge and inverse `footnote.listing` work in queries, watches and receipts on published and draft views. Derive deterministic results in Rust from the selected view. Return no rows for ordinary sections. Use the originating section, kind and source key for identity. Expose section code, kind, plain-text summary and detail, and typed related section references. Never parse text to authorize edits or infer a formal cross-listing.

Current kinds are `cross_listing` from explicit registration links, `shared_meeting` from common physical memberships, `multiple_meetings` for several independent components and `participation` for exceptional attendance or participation settings. Explain a shared component from each participant’s perspective and mention separate components. Keep diagnostics independent of descriptive footnotes.

With [meeting joins](meetings.md#meeting-joins-target), use the explicit designation for cross-listings. Distinguish shared and independent intervals on containment and avoid promising a specific time for an unplaced activity. Refresh affected details when the manager, membership or displayed time changes.
