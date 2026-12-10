Anti-entropy protocol
=====================

The v1 tree represents one complete committed term, including editable facts, prepared results, diagnostics, optional placement and published solve metadata. Store original leaf bytes when verifying. Credentials, operation receipts, local indices, pending drafts and transient solver state are outside this dataset. The versioned authorization policy inputs share the term root. Adding paths is a deliberate dataset change.

Path grammar
------------

Each slash below separates byte-string segments, never characters parsed out of a natural key. Identifiers are UTF-8. Let D be departments/{department}, C be D/courses/{course}, S be C/sections/{section}, F be D/faculty/{faculty}, P be D/programs/{program}. Expand abbreviations before hashing.

| Leaves | Canonical paths |
|--------|-----------------|
| Term and resources | term, buildings/{name}, rooms/{name}, slots/{name}, room_tags/{name}, slot_tags/{name}, course_formats/{name} |
| Organization and inputs | D/profile, P/profile, C/catalog, F/profile, F/availability, F/preferences, S/input, S/anti_conflict, P/conflicts/{group} |
| Placement | placement_present, S/placement, obsolete_assignments/{section} for missing listings |
| Authorization | authorization, containing a Record with AuthorizationState. Grants and restrictions are ordered by name. Administrator, password self-service account, and closed department names are sorted. |
| Prepared inputs | prepared/S, prepared/F/preferences |
| Effective rules | prepared/conflicts/{first}/{second}, prepared/anti_conflicts/{source}/{priority}. Insert D after prepared when all participating activities are in that department. Pair endpoints are ordered, priority is decimal. |
| Diagnostics | diagnostics/{section}/{code}, diagnostics/faculty/{faculty}/shared_day_off/{zero-based-position}, diagnostics/faculty/{faculty}/preference_balancing |
| Summaries | prepared/placement_score, prepared/preference_report, prepared/solve_metadata |

Hash and exchange
-----------------

The root is a branch at the empty path. Require a nonempty path per leaf. Reject duplicate paths and paths crossing a leaf. Leaf payloads are the exact published protobuf Record bytes. Normalize unordered sets before encoding and retain ranked list order. Sort children lexicographically by unsigned key bytes. Define U(x) as an unsigned 64-bit big-endian integer and H as SHA-256. Concatenate without separators. The domain prefix is the literal ASCII bytes of `marmot-merkle-v1`.

    leaf   = H(prefix || 0x00 || U(value length) || value)
    branch = H(prefix || 0x01 || U(child count) || entries)
    entry  = U(key length) || key || 32-byte child digest

An empty tree hashes the branch form with zero children. Changing a routing parent removes the old path and inserts the new path in one published root. The sort order of inserted leaves has no effect on the digest.

BulkLoad returns a consistent root and leaves. GetRoot returns the current digest. GetNodes takes a root and paths and returns leaf bytes or complete ordered child lists. Compare from the root downward, verify fetched nodes, and verify the assembled root before replacing the base. Child absence makes deletions discoverable. If the root expires, restart or bulk-load. WatchRoot announces the current root on attachment and hints at later roots. Coalescing, reconnects and missed intermediate states all use the same comparison. Keep serving the last verified snapshot during recovery.


Reconciliation logging
----------------------

The server logs client watches, bulk responses and node batches. After verifying a changed root, the browser and Rust clients send a best-effort reconciliation report with the previous and verified roots, the number of node request attempts and whether bulk fallback ran. The server records one round for fetching the root, one for each node request and one for a bulk fallback. The report lists added, changed and removed leaf paths for debug logging. Reports describe the client's observations and have no effect on publication or snapshot verification.
