Reading the data model
======================

One session holds a verified term. Read [the record declarations](../../../static/records.d.ts) for values and [input types](../../../static/inputs.d.ts) for patchable fields. Use the session for data access. The internal Dataset class is not a client entry point.

    const rows = session.inputs("course");
    const stop = session.watchInputs("section", renderSectionRows);
    const { sections, meetings, placement } = session.timetable();
    const calendar = session.calendar();

Each input row contains `ref` and `value`. Use the supplied reference in `readInput` and edits. Use natural keys in links, including spaces and suffixes. A rename changes identity and the service updates references atomically. A program's department is its affiliation. A conflict group needs all three key parts. Never derive identities from labels, formatted inspection keys or employee IDs.

| Input kind                      | Reference key                 | Meaning |
|---------------------------------|-------------------------------|---------|
| department, program             | name                          | Organization and curriculum owner |
| building, room, slot            | name                          | Facility prefix, room name or weekly time |
| room_tag, slot_tag              | name                          | Named sets of rooms or slots |
| course                          | code                          | Catalog facts and optional plan |
| faculty                         | name                          | Profile, appointment, limits and releases |
| preferences, availability       | faculty name                  | One optional list per person for each kind |
| section                         | registration code             | One listing, roster and registration details |
| section_meeting                 | local numbered code           | Registration's link to a meeting |
| meeting                         | owner's numbered code         | Physical activity and eligible choices |
| student_group                   | name plus department, program | Ordered course requirements with alternatives |
| conflict_group                  | name plus department, program | Program rule |
| anti_conflict                   | source selector               | Same-slot rule |

`calendar()` supplies dates and holidays. Use `inputs` for published, authored values. `readInput(ref)` includes draft changes and can return undefined for missing or deleted records. Choose add or edit accordingly. References preserve identity across rendering, but keep using the original reference for an uncommitted rename. An absent optional scalar is null. Preserve explicit zeros, empty lists and false values.

`watchTimetable` returns registrations and distinct physical meetings from one verified state. A registration row has `section`, `title`, `instructors`, effective `details` and `memberships`. A meeting row has authored `meeting`, prepared `domain`, `block`, effective `placement` and raw `stored`. Use `domain.listings` to open all participating registrations. A linked identifier can lie outside a filtered view. Read the referenced object directly or explicitly broaden the scope.

The session's scope filters top-level reads. A program can include courses outside its department. A faculty view follows teaching and attendance, and can include dependent facilities. Use college scope for a full facility picker or a grid that must show other departments' bookings. Change scope only with a closed draft. A deleted selection returns empty lists. Refresh the picker from `scopes()` and ask for another choice.

`inspect` and `watchInspection` remain useful for text search and generic detail panes. `summary()` provides whole-term counts. `lints()` returns structured references for navigating to findings. Use `draftReports()` for prospective reports. Scope never changes write authority.
