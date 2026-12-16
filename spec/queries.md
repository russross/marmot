Query execution
===============

See the [public API](api.md) for the expression grammar and [relationships](relationships.md) for edge semantics. Each selection starts with one kind and optionally an exact identity. Evaluate steps left to right. Every step yields a set of one kind. Set combinations reject unlike kinds even for empty inputs. Equality tests compare JSON values structurally. Prefix tests are case-sensitive. Order distinct results deterministically by serialized natural identity. Project after selection. Included edges preserve the parent and contain arrays of projected rows. Derived rows lacking natural keys use snapshot-local ordinal strings and cannot be written.

Query execution is synchronous against one verified root. Published results have null revision. A local revision identifies draft projections within a session. Cache graph construction by view version. Do not share mutable result records with the index. Query authored preferences and anti-conflicts separately from their effective counterparts.

Capture the expression on subscription and emit the initial result immediately. Reevaluate after synchronized changes and relevant draft events. Suppress equal projected results, even when unrelated data changes the root. A rename removes an old identity and adds a new one. Missing valid keys return empty results. Projection failure is an unavailable event. Recovery delivers a replacement. Closing the session clears subscriptions.


Selection and delivery
----------------------

Rust executes selections, traversal, comparisons and projection for native callers and WASM. The session builds one immutable index per view version from the same verified records and calculated reports. The TypeScript builder serializes directly into the JSON expression consumed by this evaluator. Validate traversals against the catalog even for an empty set.

*   Compare scalar fields with lt, le, gt or ge using numeric or lexical order. Null never passes ordered comparison. Test null explicitly with eq.
*   An exists step keeps sources with at least one target in a supplied selection of the relation's destination kind. A count is the number of distinct selected roots before projection. Return one numeric row including for zero.
*   A named batch returns one row containing a map from names to result arrays at one root and revision. A batch watch emits the complete map once for each observed result change.
*   Page size is 1 through 1000. Bind the cursor to the expression, root and revision. Reject a cursor from another evaluation base. Pages bound response size. The local evaluator can materialize all matching rows before slicing.
*   Expose workloads, lints, effective assignments, effective preferences, effective anti-conflicts and violations as ordinary result kinds. Preserve violation multiplicity with result-local ordinal identities.
