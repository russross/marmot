Marmot client changes
=====================

Compare the release recorded by the UI with [the deployed release](release.json). Apply later entries in chronological order. Record the integrated identifier after checking the affected workflows. A term snapshot root changes as people edit data and cannot identify a software release.


2026-12-15.2
------------

Shared development began on December 15 with this release. Saved changes persist across releases. The transition requires no client changes. Use isolated data for test writes. Check this log for API changes and upgrade steps on each release.

Reload the browser module, WASM and declarations together. Authorization version 7 requires the matching client. Include `student_group` in exhaustive input switches and `studentgroups` in inspection lists. Preserve room `departments` when editing facilities. Review [allocation permissions](marmot/references/facilities.md) and [student group choices](marmot/references/curriculum.md). Only acting college administrators can edit hard curriculum rules. The shared Fall 2027 term includes Fall 2026 enrollment.


2026-12-15.1
------------

Initial client integration baseline. Start with the [integration guide](index.md). Existing prototypes can replace mock stores with scoped `watchInputs` and `watchTimetable` subscriptions. Keep the physical meeting key for placement. Use `draftReports`, `destinations` and `score` for feedback, and `policy` and `submissionHistory` for department status. New planning and historical fields can be absent. Preserve unknown values when editing older records.

The library and declarations must come from this release together. Rebuild bundled clients and reload open pages. No previous integrated UI release requires conversion.
