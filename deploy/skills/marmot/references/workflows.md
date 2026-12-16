Scheduling queries
==================

*   A department's listings use `from("department", name).via("sections")`. Follow instructors to include colleagues from outside the department.
*   A program's SD listings use `from("program", name).via("sections").prefix("code","SD ")`. Use explain on the program and each listing for supporting groups. Disabled groups count for discovery.
*   Follow memberships, physical, prepared and eligibleRooms to inspect effective options. Follow physical then assignment for stored placements. Treat obsolete assignments as repair data.
*   Compare `from("faculty", name).via("teaches")` with `from("faculty", name).via("attends")`. Workload follows teaching. Room and time checks use effective meetings.
*   Select `room` with departments for raw allocations. Traverse allocatedTo for the effective set including open rooms. Check SpecifyRoom separately from placement and allocation overrides.

Finish selections with select or selectAll. Read the [session API](../../api.md) before staging changes.
