Anti-entropy protocol
=====================

The v1 tree represents one complete committed term, including editable facts, prepared results, diagnostics, optional placement and published solve metadata. Store original leaf bytes when verifying. Credentials, operation receipts, local indices, pending drafts and transient solver state are outside this dataset. The versioned authorization policy inputs share the term root. Adding paths is a deliberate dataset change.

Path grammar
------------

The root has one child per populated object type. Publish the read-only submission history singleton only after the first [department transition](authorization.md#department-submission-history). A singleton is a leaf directly under the root. A collection is a branch with one leaf per natural key. No leaf has more than two path segments. Department membership, course ownership and relationships live in the records. Only identities that include those fields use them in keys.

Each segment is UTF-8. For an editable record, split the canonical logical key at its first slash only. A slash inside the identifier stays in the second segment. For a composite key join the components below in order with a single NUL byte between adjacent components. Components cannot contain NUL. Write numeric components as unsigned decimal without leading zeroes.

| Root child                                                                             | Second segment                                             |
|----------------------------------------------------------------------------------------|------------------------------------------------------------|
| `term`, `placement`, `authorization`, `submission_history`                                                   | None                                                       |
| `department`, `program`, `building`, `room`, `slot`, `room_tag`, `slot_tag`, `faculty` | Name                                                       |
| `course`, `section`, `section_meeting`, `meeting`, `prepared_meeting`                  | Code                                                       |
| `prepared_join`                                                                       | Stable opaque join ID                                      |
| `availability`, `preferences`, `prepared_preferences`                                  | Faculty name                                               |
| `conflict_group`, `student_group`                                                      | Department, program, group name                            |
| `assignment`                                                          | Physical meeting key                                               |
| `prepared_section_conflict`                                                            | First section code, second section code in canonical order |
| `anti_conflict`, `prepared_anti_conflict`                                                               | Department, program and local name separated by `\0`                              |
| `diagnostic`                                                                           | `section`, section code, diagnostic code                   |
| `diagnostic`                                                                           | `faculty`, faculty name, `shared_day_off`, request index   |
| `diagnostic`                                                                           | `faculty`, faculty name, `preference_balancing`            |
| `prepared_placement_score`, `prepared_preference_report`, `prepared_solve_metadata`    | None                                                       |

For a grouped curriculum rule append a third component `group` to the second segment of `prepared_section_conflict`. This distinguishes the offering pair from a physical conflict on the same two keys.

The `prepared_` prefix distinguishes effective records from authored ones. Keep every raw assignment at its physical key even when the meeting is missing. Diagnostics mark invalid assignments. Request indices start at zero. Authorization contains one Record with AuthorizationState. Order grants and restrictions by name. Sort administrator, password self-service account and closed department names.


Hash and exchange
-----------------

The root is a branch at the empty path. Require a nonempty path per leaf. Reject duplicate paths and paths crossing a leaf. Leaf payloads are the exact published protobuf Record bytes. Normalize unordered sets before encoding and retain ranked list order. Sort children lexicographically by unsigned key bytes. Define U(x) as an unsigned 64-bit big-endian integer and H as SHA-256. Concatenate without separators. The domain prefix is the literal ASCII bytes of `marmot-merkle-v1`.

    leaf   = H(prefix || 0x00 || U(value length) || value)
    branch = H(prefix || 0x01 || U(child count) || entries)
    entry  = U(key length) || key || 32-byte child digest

An empty tree hashes the branch form with zero children. A rename removes the old key and inserts the new key in one published root. An affiliation change alone leaves the object at its existing key. The sort order of inserted leaves has no effect on the digest.

BulkLoad returns a consistent root and leaves. GetRoot returns the current digest. GetNodes takes a root and paths and returns leaf bytes or complete ordered child lists. Compare from the root downward, verify fetched nodes, and verify the assembled root before replacing the base. Child absence makes deletions discoverable. If the root expires, restart or bulk-load. WatchRoot announces the current root on attachment and hints at later roots. Coalescing, reconnects and missed intermediate states all use the same comparison. Keep serving the last verified snapshot during recovery.


Reconciliation logging
----------------------

The server logs client watches, bulk responses and node batches. After verifying a changed root, the browser and Rust clients send a best-effort reconciliation report with the previous and verified roots, the number of node request attempts and whether bulk fallback ran. The server records one round for fetching the root, one for each node request and one for a bulk fallback. The report lists added, changed and removed leaf paths for debug logging. Reports describe the client's observations and have no effect on publication or snapshot verification.
