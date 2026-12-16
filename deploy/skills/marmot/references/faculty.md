People, teaching and preferences
================================

A faculty member's reviewed name is a natural key. Preserve optional `first_name`, `middle_initial`, `last_name`, `employee_number`, `phone` and `position`. Imported spellings can differ from the name used in schedules. Position codes indicate appointments. Tenure is unknown. Editing a position does not recalculate workload limits. A rename is a separate identity change. Teaching outside the home department does not transfer affiliation.

Workload
--------

Use `session.workloads()` for published values or `session.draftReports().workloads` for a projected edit. A scoped report includes each visible person's contributions across departments. Count the section's total workload once per primary registration, split equally over its instructors. An unscheduled offering can carry credit. Additional meetings, attendance overrides, placements and whole-section aliases contribute no additional workload.

The term's gross minimum and maximum are independent nullable bounds. Releases are non-teaching workload. A person teaching 9 credits with a 3-credit chair release has 12 combined credits against an unchanged minimum of 12. Edit `releases` as a complete array of `{description,credits}` entries. Require a nonblank reason and positive credits. Preserve duplicates and order. With unknown contributions, show the known total as “at least”. The maximum can still be exceeded. Suppress a claim of shortfall until all contributions are known. Use the provided findings.

Availability
------------

Use `availability` keyed by faculty name. Each window has `days`, `start` and `end` in minutes from midnight. A slot needs continuous coverage on every active day by each applicable instructor. Adjacent windows can combine. Exact blocked slots are hard exclusions. Distinguish them visually from avoid requests. Explicit meeting choices can bypass ordinary windows. Review changes for newly unplaced meetings.

Ranked preference editor
------------------------

Use `preferences` keyed by faculty name. Edit the representative `days` mask and the ordered `requests` list together. At most 90 requests. Index zero has stated priority 10. Supply null for unused optional scalar fields, `[]` for unused targets, and null for `effective_priority`. The service derives effective priorities and meeting expansion. Example request for a free day:

    { kind: 1, section: null, slot: null, other_faculty: null,
      minutes: null, targets: [], effective_priority: null }

| Kind | Intent                                  | Additional values |
|-----:|-----------------------------------------|-------------------|
| 1    | One day off                             | None |
| 2    | No day off                              | None |
| 3    | Same day off as a colleague             | `other_faculty`, reciprocal request and matching days |
| 4    | Even spread over occupied days          | None |
| 5    | Avoid back-to-back room changes         | None |
| 6    | Minimize distinct rooms                 | None |
| 7    | Avoid one concrete slot                 | `slot` |
| 8    | Avoid rooms on a listing or component   | `section` and room tag `targets` |
| 9    | Avoid times on a listing or component   | `section` and slot tag `targets` |
| 10   | Match time patterns                     | `targets` naming unambiguous sections or numbered meetings |
| 11   | Avoid short gaps between clusters       | `minutes` |
| 12   | Avoid long gaps between clusters        | `minutes` |
| 13   | Avoid short clusters                    | `minutes` |
| 14   | Avoid long clusters                     | `minutes` |

Interval bounds accept 51 through 720 minutes. Gaps of at most 50 minutes join a cluster. A short-cluster preference waives one shortest cluster per checked day. Even spread compares nonempty days. Matching patterns compares the number of days and the duration, so MWF at 9 and MWF at 10 can match. It cannot ensure identical weekdays or simultaneous starts.

Keep inactive entries in order and display `preference.inactive` findings beside them. Eligibility or roster changes can reactivate them. Preparation balances active priorities using the impact of each ranked prefix on feasible local schedules. The same stated rank need not have the same effective priority for two people. Use faculty inspection for effective text and the [score report](placement.md) for consequences. No independent weight scale, preparation-count limit or automatic choice of modality is available.
