Input data graph
================

A database contains one term. The identity of a listing is its section code. Each physical meeting has one owner key, even when several listings attend. A faculty member's assignment view and the instructor list on a section edit the same roster. Catalog identity, teaching responsibility, department affiliation, and curriculum interest are independent relationships. Each program and faculty profile must reference a department in the resulting input graph. Each course references its department, and catalog entries for its prerequisites and corequisites. Each section references a catalog course and a department. A conflict group belongs to a program in its department and includes groups from that same program. Curriculum course and section selectors reference catalog entries and listings in the resulting graph. Renames preserve those references.

For a numeric section identifier, a trailing uppercase `A` or `B` denotes the first or second half of the term. All other section codes denote full-term meetings. The suffix stays in the natural key. Preparation derives the block, and a rename can change it. A cross-list shares its primary's block, and each numbered meeting inherits its listing's block.

RPC record layouts
------------------

Each row is a variant of `marmot.sync.v1.Record.value`. Names in parentheses are fields in wire order. The normative numeric tags, scalar widths, presence and preference-kind enum values are in [sync.proto](../proto/sync.proto). In the layouts below, brackets denote repeated fields, and a question mark denotes explicit optional presence. Natural keys are strings. Names and codes identify their records unless an owner or composite key is specified.

| Record | Fields |
|--------|--------|
| Term (singleton) | name, start_date, end_date, [holidays] |
| Department, Building | name |
| Program | name, department |
| Course | code, department, title, [prerequisites], [corequisites], section_count_override?, minimum_credits?, maximum_credits?, [rotations], short_title?, description?, workload_credits?, minimum_contact_hours?, maximum_contact_hours?, schedule_type?, enrollment_classification?, delivery_method?, required_course?, [rotation_details], rotation_hiatus? |
| Room | name, building, capacity |
| Slot | name, days, start, duration |
| RoomTag, SlotTag | name, [rooms] or [slots] |
| Faculty | name, department, employee_number?, phone?, minimum_workload_credits?, maximum_workload_credits? |
| FacultyAvailability (one per faculty) | faculty, [windows], [blocked_slots]. Each window has days, start, end. |
| FacultyPreferenceList (one per faculty) | faculty, days, [requests]. Each request has kind, section?, slot?, other_faculty?, minutes?, [targets]. Preparation supplies effective_priority? and [meetings]. |
| Section | code, department, course, [rooms], [slots], [faculty], requires_room, [room_tags], [slot_tags], primary_section?, meeting_of?, unscheduled, credit_hours?, [room_penalties] (prepared), workload_credits?, seats_capacity?, waitlist_capacity?, campus?, contact_hours?, schedule_type?, enrollment_classification?, delivery_method?, shared_from?, attending_faculty? ([names]), counts_toward_contact?, participates_in_curriculum?, [overlaps] (faculty, other, reason), [listings] (prepared) |
| ConflictGroup | department, program, name (together the key), priority, [courses], [sections], [includes], reduction? |
| AntiConflict (one per source section) | section, priority, [courses], [sections] |
| Placement, Assignment | Singleton presence marker with no fields. Each assignment contains section, slot, room?. Absence of an assignment for an existing activity means unplaced. |

Canonicalize semantic sets by sorting and removing duplicates. Preserve the ordering of preference requests. Replacing an ordered list changes one logical object. A group include names another group in the same department and program. Time values use minutes from midnight and a seven-bit weekday mask. Intervals are half open. Credit and workload ranges preserve absent bounds. A roomless synchronous meeting still needs a slot. Unscheduled offerings can carry workload.

Editable facets
---------------

Faculty profile, affiliation, workload range, hard availability, teaching roster, and ordered preference list have distinct edit meanings. A roster edit acts on its section. Separate a section's registration details, delivery and workload, room eligibility, time eligibility, listing links and actual placement. A preference referencing a section belongs to the faculty list. Course catalog details, offering rotations and section-count overrides, facility definitions and named group memberships can have different editors. Each program conflict group and each anti-conflict rule owns its complete membership. Administrative grants and delegated controls are defined in [Authorization](authorization.md).

The RPC currently compares a whole Faculty or Section value. A logical permission boundary can be narrower. A rename updates the addressed natural key and references atomically. The term importer creates related objects together and applies reviewed assignments in a second transaction.

Authoring conventions and preference payloads
---------------------------------------------

The seeder uses COURSE-SECTION identifiers such as `CS 2450-01`. A slot name such as `TR1030+75` encodes day letters MTWRFSU, four-digit start time, and duration in minutes. Its decoded fields are the wire representation. Seed helpers create a namesake tag for each room or slot. A mixed section tag list resolves room tags first, then slot tags, then a parseable concrete time. A tag selects allowed options. Section-specific avoidance requests affect only options already allowed. Fixed credits can be inferred from the catalog. Keep variable-credit values and workload overrides on the original listing.

The representative day mask belongs to the ordered list. Position zero gives stated priority 10. The list may contain up to 90 requests. Reference the [wire enum](../proto/sync.proto) for the precise discriminants.

| Request family | Payload |
|----------------|---------|
| Want a day off, want no day off, spread evenly, avoid room switches, minimize rooms | Kind alone. The list supplies representative days where relevant. |
| Want the same day off | other_faculty identifies the requested partner. |
| Avoid a slot | slot identifies a concrete slot. |
| Avoid rooms or times for one section | section identifies the listing and targets names the room or time-slot tags. |
| Use the same time pattern | targets names the participating sections. |
| Bound cluster or gap duration | minutes supplies a lower or upper bound. Current input accepts 51 through 720 minutes and uses a 50-minute within-cluster gap. |

Course credits and faculty workload bounds require finite, nonnegative values and ordered bounds when both are supplied. Registration seat and waitlist capacities belong to the listing. Shared configuration changes, such as altering a named tag, reprepare all consumers of that tag.

Section credit_hours, workload_credits, contact_hours, schedule_type, enrollment_classification and delivery_method are nullable refinements. A supplied value, including zero, wins. Otherwise inherit the corresponding course field. Equal known credit and weekly contact-hour bounds give a single value. Other bounds require a choice. A course allowing both in-person and online delivery requires a section choice. Section workload is the total for the whole teaching roster. Preserve missing values without estimating one field from another.


Multiple meetings per section
-----------------------------

Keep a registration listing's identity when adding independently placed meetings. Single-meeting interactions remain unchanged. Number the section's meetings starting at 1 and allow direct references to a physical meeting shared with another section. A whole-section alias shares the complete set. Each distinct physical meeting has one placement. Derive the term block from the section. Distinct meetings of the same offering always hard conflict with one another.

The listing record owns the first meeting inline. Reserve a final dot and digits. Store further meetings as Section records named `BASE.N` with `meeting_of: BASE` and a decimal number from 2 through 4294967295 without leading zeroes. Allow gaps. Copy the listing's course and department. Keep registration fields and the teaching roster on the listing. Optional contact hours and schedule type on an extra meeting describe its own bell rule. A listing rename carries its meetings and all references with it.

Use `shared_from` to refer directly to another physical owner in the same block. A reference has no room, time, attendance or overlap settings of its own. Require explicit attendance on the owner when teaching rosters differ. Reject chains and duplicate participation. A whole-section alias uses `primary_section` and inherits every meeting of that primary.

Use the bare code for the first physical owner and `.1` for an explicit first selector. A bare listing selects the complete offering in curriculum groups, anti-conflict targets and section avoidance. Conflict groups take listing keys only. Require one meeting per anti-conflict source and per matching-pattern target.

Keep workload and teaching assignments on the section. A physical meeting inherits attending faculty or specifies an explicit list, which may be empty. Each section's meeting reference independently controls inclusion in contact minutes and curriculum conflicts. Both default to true. Keep actual room and time requirements independent of those settings.

Presets supply editable values. The SI preset sets empty faculty attendance, excludes minutes from the section's contact total, applies the one-hour SI bell rule and includes the meeting in curriculum conflicts. Students qualify for the SI section and are expected to attend. Its extra meeting adds no registration choice. Preserve distinct sections when they share a lecture and have different supplementary meetings.

Allow a faculty-specific exception to the automatic conflict between two physical meetings at any eligible time. Attach an overlap entry with the attending faculty member, other physical key and nonblank reason to the endpoint excluded from that instructor's preference roster. Require both meetings to have that attendee. Reject duplicate unordered pairs per faculty. The exclusion lasts for the life of the exception, including when the two meetings move apart. Preserve all independent constraints. See the [meeting design](../doc/meeting-design.md) for preparation, scoring and implementation details.


Course catalog metadata
-----------------------

Course workload credits describe the course-level workload, while section workload remains the listing-specific roster total. Contact hours are weekly hours with optional minimum and maximum values. Schedule type uses normalized lowercase names with underscore separators. Enrollment classification uses the CourseLeaf classification code, such as `C-3` or `SV`. Delivery method uses `in_person`, `online`, `in_person_and_online`, or `not_applicable`. A missing value remains absent. `required_course` preserves the catalog response independently of program requirements. Rotation details use `fall_every`, `fall_odd`, `fall_even`, and corresponding spring and summer values. The existing rotations list retains the associated season names. `rotation_hiatus` distinguishes a stated hiatus from a blank rotation. CourseLeaf seed selection excludes hiatus records.
