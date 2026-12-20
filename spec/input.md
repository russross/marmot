Input data graph
================

The repository design in `spec/authority.md` revises teaching assignments and meeting keys. The current contract below remains in force until migration.

A database contains one term. The identity of a listing is its section code. Its course determines its department. Transferring a course moves every listing with it. Each physical meeting has one owner key, even when several listings attend. A faculty member's assignment view and the instructor list on a section edit the same roster. Catalog identity, teaching responsibility, department affiliation, and curriculum interest are independent relationships. Each program and faculty profile must reference a department in the resulting input graph. Each course references its department, and catalog entries for its prerequisites and corequisites. Each section references a catalog course and a department. A conflict group belongs to a program in its department and includes groups from that same program. Curriculum course and section selectors reference catalog entries and listings in the resulting graph. Renames preserve those references.

For a numeric section identifier, a trailing uppercase `A` or `B` denotes the first or second half of the term. All other section codes denote full-term meetings. The suffix stays in the natural key. Preparation derives the block, and a rename can change it. A cross-list shares its primary's block, and each numbered meeting inherits its listing's block.

Offering plans and history
--------------------------

Department Objectives edits the same registrations, teaching rosters and meeting options used for scheduling. A chair chooses the teaching roster. The solver chooses placements only. Retain optional requested section counts, faculty pools, and course and faculty participation flags alongside actual inputs in the term database. Report discrepancies without requiring agreement, changing assignments, or changing solver eligibility. Keep requested counts independent of the existing curriculum count override. Preserve historical enrollment with its source term separately from planned capacities. The resolved Argos waitlists provide no useful historical demand signal.

Course and faculty `planned` flags are nullable. Missing means undecided. Compare a course's requested count with its actual registration count, including cross-listed sections and unscheduled listings. A nonempty faculty pool names possible instructors and follows faculty renames. An empty pool makes no assertion. A registration's nonnegative historical enrollment and nonblank source term must be supplied together or both absent. The building key is its room prefix, with an optional display name. Room type and bell conventions use existing tags.


Student groups
--------------

A program owns separate student groups and conflict groups. They can have the same name. Each student group has a description, optional expected headcount, participation switch, explicit priority 1–9 and an ordered list of requirements. Within a requirement, a nonempty set of catalog courses expresses alternatives. Follow course, program and department renames. Validate references even when the group is disabled.

For now, prepare each enabled group as one standalone conflict clique at its priority over the union of its courses. Apply a reduction of 10 to every requirement with multiple alternatives, as in Software Engineering's database choice. As with authored reductions this cancels soft pressure for the pair across its program, including pressure from other rules. Preserve independent hard constraints and other programs' contributions. Generate no include links. Generated rules are internal to [conflict preparation](scoring.md) and never appear as editable conflict groups. Headcounts do not affect scoring. A disabled group contributes neither boosts nor reductions.


RPC record layouts
------------------

Each row is a variant of `marmot.sync.v1.Record.value`. Names in parentheses are fields in wire order. The normative numeric tags, scalar widths, presence and preference-kind enum values are in [sync.proto](../proto/sync.proto). In the layouts below, brackets denote repeated fields, and a question mark denotes explicit optional presence. Natural keys are strings. Names and codes identify their records unless an owner or composite key is specified.

| Record | Fields |
|--------|--------|
| Term (singleton) | name, start_date, end_date, [holidays] |
| Department | name |
| Building | name, display_name? |
| Program | name, department |
| Course | code, department, title, [prerequisites], [corequisites], section_count_override?, minimum_credits?, maximum_credits?, [rotations], short_title?, description?, workload_credits?, minimum_contact_hours?, maximum_contact_hours?, schedule_type?, enrollment_classification?, delivery_method?, required_course?, [rotation_details], rotation_hiatus?, planned?, requested_sections?, [faculty_pool] |
| Room | name, building, capacity, [departments] granting peer access. See [room allocation](authorization.md#room-allocation). |
| Slot | name, days, start, duration |
| RoomTag, SlotTag | name, [rooms] or [slots] |
| Faculty | name, department, employee_number?, phone?, minimum_workload_credits?, maximum_workload_credits?, first_name?, middle_initial?, last_name?, position?, [releases], planned? |
| FacultyAvailability (one per faculty) | faculty, [windows], [blocked_slots]. Each window has days, start, end. |
| FacultyPreferenceList (one per faculty) | faculty, days, [requests]. Each request has kind, section?, slot?, other_faculty?, minutes?, [targets]. Preparation supplies effective_priority? and [meetings]. |
| Section | code, course, [faculty], [allocations], unscheduled, credit_hours?, workload_credits?, seats_capacity?, waitlist_capacity?, campus?, contact_hours?, schedule_type?, enrollment_classification?, delivery_method?, enrollment_term?, historical_enrollment? |
| SectionMeeting | code, meeting_id?, meeting, contained, [rooms], [room_tags], [slots], [slot_tags], attending_faculty? ([names]), counts_toward_contact?, within_section?, participates_in_curriculum?, participates_in_matching?, reason |
| Meeting | code, join_id?, manager?, cross_listed, [rooms], [slots], [room_tags], [slot_tags], requires_room, display_only, contact_hours?, schedule_type?, [additional_faculty], [effects], [overlaps], [room_exceptions], reason |
| ConflictGroup | department, program, name (together the key), priority, [courses], [sections], [includes], description?, reduction? |
| StudentGroup | department, program, name (together the key), priority (required), description?, headcount?, enabled, [requirements] each containing [courses] |
| AntiConflict (named within a program) | department, program, name, section, priority, [courses], [sections] |
| Placement, Assignment | Singleton presence marker with no fields. Each assignment contains section, slot, room?. Absence of an assignment for an existing activity means unplaced. |

Canonicalize semantic sets by sorting and removing duplicates. Preserve the ordering of preference requests. Replacing an ordered list changes one logical object. A group include names another group in the same department and program. Time values use minutes from midnight and a seven-bit weekday mask. Intervals are half open. Credit and workload ranges preserve absent bounds. A roomless synchronous meeting still needs a slot. Unscheduled offerings can carry workload.

Faculty workload
----------------

The faculty name remains the natural key. Optional structured name components preserve source spelling independently of the reviewed display name. Position is the source appointment code. It does not establish tenure status. A position change leaves the term's workload bounds unchanged.

A section stores a sorted roster and optional individual teaching allocations. Each allocation contains an assigned faculty name and finite nonnegative credits. Allow at most one allocation per instructor. Persist the nullable override on the corresponding teaching edge. Preserve zero, rename references with the faculty member, and remove the override when the edge ends. See [teaching shares](meetings.md#faculty-commitments).

Each faculty record owns an ordered list of non-teaching workload releases. Each entry has a nonblank description and a finite positive credit value. Preserve repeated entries. Replace the list as a unit under faculty workload authority. Add every release once to the [teaching shares](meetings.md#faculty-commitments) before comparing against either bound. A release never changes a bound or affects availability, placements or solver scoring. If a teaching contribution is unknown, report the known subtotal as a lower bound. Suppress minimum findings and report a maximum violation only if that subtotal already exceeds the maximum.


Editable facets
---------------

Faculty profile, affiliation, workload range, hard availability, teaching roster, and ordered preference list have distinct edit meanings. A roster edit acts on its section. Separate a section's registration details, delivery and workload, room eligibility, time eligibility, listing links and actual placement. A preference referencing a section belongs to the faculty list. Course catalog details, offering rotations and section-count overrides, facility definitions and named group memberships can have different editors. Each program conflict group and each anti-conflict rule owns its complete membership. Administrative grants and delegated controls are defined in [Authorization](authorization.md).

The RPC currently compares a whole Faculty or Section value. A logical permission boundary can be narrower. A rename updates the addressed natural key and references atomically. The term importer creates related objects together and applies reviewed assignments in a second transaction.

Authoring conventions and preference payloads
---------------------------------------------

The seeder uses COURSE-SECTION identifiers such as `CS 2450-01`. A slot name such as `TR1030+75` encodes day letters MTWRFSU, four-digit start time, and duration in minutes. Its decoded fields are the wire representation. Seed helpers create a namesake tag for each room or slot. A mixed section tag list resolves room tags first, then slot tags, then a parseable concrete time. A tag selects allowed options. Section-specific avoidance requests affect only options already allowed. Fixed credits can be inferred from the catalog. Keep variable-credit values and workload overrides on the original listing.

The representative day mask belongs to the ordered list. Position zero gives stated priority 10. The list may contain up to 90 requests. See [client preference inputs](api.md#faculty-preference-inputs) for numeric request kinds and the [wire enum](../proto/sync.proto) for their definitions.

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

See [meetings](meetings.md) for identity, participation, defaults, authority and exception invariants. Reserve a final dot followed by decimal digits for numbered membership selectors. A bare section key selects a registration. A physical meeting key always includes its owner's local number. Assignment.section stores that physical key.

Use listing keys for conflict groups. Require one physical meeting for a matching-pattern target or an anti-conflict source. Room and time avoidance and anti-conflict targets accept a listing or a numbered selector.


Course catalog metadata
-----------------------

Course workload credits describe the course-level workload, while section workload remains the listing-specific roster total. Contact hours are weekly hours with optional minimum and maximum values. Schedule type uses normalized lowercase names with underscore separators. Enrollment classification uses the CourseLeaf classification code, such as `C-3` or `SV`. Delivery method uses `in_person`, `online`, `in_person_and_online`, or `not_applicable`. A missing value remains absent. `required_course` preserves the catalog response independently of program requirements. Rotation details use `fall_every`, `fall_odd`, `fall_even`, and corresponding spring and summer values. The existing rotations list retains the associated season names. `rotation_hiatus` distinguishes a stated hiatus from a blank rotation. CourseLeaf seed selection excludes hiatus records.
