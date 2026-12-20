Authorization
=============

The repository design in `spec/authority.md` revises schema 10 policies, action mapping and delegation. The current contract below remains in force until migration.

All scheduling data is readable by every scheduling user. Cedar governs mutations to scheduling facts and mutations to authorization controls. The server authenticates scheduling commits and checks committed Cedar grants for each changed facet and effective placement change. Client inspection scopes filter views. Draft review and commit consult the same Cedar evaluator.

Requests and resources
----------------------

Use the authenticated user as principal. Bind the selected acting role to a role grant verified for that user. A request identifies one typed action, resource and typed context. Derive these from the logical edit, committed identities and server-known term. A resource addresses an editable facet in [the input graph](input.md), one activity placement, or a named administrative control. Use readable natural primary keys for Cedar entity IDs. For a composite identity, encode its natural key components unambiguously. A rename moves every reference, including policy bindings and grants, to the new key in the same transaction. Deleting an entity must remove its grants or reject the deletion while they exist, so a new entity using the name starts without the former grants. Placement bindings belong to live activities. A raw assignment retained for repair does not keep those bindings after its activity disappears.

Faculty records and lists expose Cedar’s optional `facultyOwner` relationship to a User. Sections and placements expose an optional `instructors` set of Users. Departments remain typed parent entities. Each additional meeting inherits the listing's teaching roster for placement authority. Attendance and preference exclusions do not transfer that authority. Check placement and physical time and room choices against the managing meeting alone. Set `meeting.manager` to a participating department in the same transaction that introduces a second department. With one department the manager defaults to that department. The current manager can hand off placement and room and time choices by changing this field to another participating department. Apply the same scope to solver admission and commits. For a placement, identify the physical activity, its managing department, and its assigned instructors. A grant or restriction can target an exact resource within a specified department. Cedar checks both the natural resource key and the resource’s current department. Group policies by entity membership or action groups in the schema. Curriculum interest and visibility alone convey no management authority. Program delegation and faculty affiliation are independent.

Each stable Meeting belongs to its own Section. Its attendance and optional join are attributes. MeetingJoin belongs to all its members and names its scheduling manager, member departments and common ScheduleOptions. Participation records hold individual options. One Placement belongs to each unjoined Meeting or entire MeetingJoin, including when unplaced. Member selectors resolve to the same placement. A handoff request supplies the proposed department in context. Cedar checks current management and committed membership. Preparation requires surviving participation.

The schema assigns distinct Cedar types to course, section, faculty, preference and availability lists, program, curriculum rules, facilities, meeting participation, meetings and placements. A teaching assignment belongs to its section and faculty. Neither parent inherits authority over the other. Record bindings use Cedar equality. Department and term bindings use membership. Reuse a validated policy set only when the term and complete grant and restriction inputs are identical. Verify each new entity projection against the schema before publication.


Policy representation and administration
---------------------------------------

Persist the authorization schema version, policy identifiers and bindings, provenance, role assignments, and delegation facts in the term database. The version identifies the built-in Cedar policies and templates compiled into the shared evaluator. Opening a term database requires a matching version. Replicate the effective policy inputs at the same verified root as scheduling data. Derive entity facts such as instructor assignments from the canonical scheduling graph. Credential verifiers and session secrets stay server-private. Native and WASM evaluators use the same pinned Cedar version, schema, entity projection and request construction.

Store concrete policy targets, role grants, and template bindings in typed relational tables with foreign keys to their natural-key targets. Use `ON UPDATE CASCADE` to carry bindings through renames. Hydrate Cedar entities and policy bindings when loading the committed state. A virtual column may format a readable Cedar ID from its natural key components. Prepare and validate the resulting policy set before publishing the new root.

Authorize each administration macro on its bounded resource under committed policy. For example, a college administrator grants a chair authority to open or close self-service preference editing in Computing. Opening it installs a validated permit scoped to the acting faculty member's own list in Computing. Withdrawing the opening removes that macro's policy by ID. Freezing edits installs a forbid on the specified scope. Keep control over existing settings and authority to change settings independently expressible. Apply each macro's resulting policy changes atomically. A chair can invoke only macros and scopes granted to that chair.

Evaluation
----------

Schema 10 uses one scheduling policy set per grant book. Give permit and forbid bindings distinct ID namespaces. Submit each action and resource once. Restrict the determining permit IDs to the selected sources and session limits. An unrelated matching permit cannot satisfy a selected grant. Keep the committed graph immutable. When checking a proposed scope, pass the transaction-derived ownership, program and subject facts in typed request context. Detect an explicit restriction on personal editing only from a deny with a determining policy. A permit reason is never evidence of a restriction.

Browser inspection prepares the scheduling grant book, resource index and Cedar entities when the verified snapshot changes. Keep session limits outside the shared snapshot and apply them on each check. Preserve the prior cache if preparation fails.

A matching permit is required. Any matching forbid overrides every permit. Policy ordering and organizational rank do not resolve conflicting results. Cedar skips policies that produce evaluation errors and returns diagnostics. Marmot requires a validated schema and policy set and rejects a mutation on evaluation error. Validate policy changes before publication. The server independently authorizes the entire write set at commit under the prior committed authority. Reading a dependency for score calculation grants no ability to write it. The client previews the same decision for its own verified root. See [Cedar authorization semantics](https://docs.cedarpolicy.com/auth/authorization.html).

Mapping edits to requests
-------------------------

Use the semantic difference between the committed and proposed records to construct requests. All changed facets in one RPC replacement require authorization. Context identifying a removed instructor, old department or destination is derived from the compared values.

| Concrete mutation | Resources addressed |
|-------------------|---------------------|
| Faculty edit | Profile/contact, administrative identity (including structured names and position), affiliation, or workload range and releases for that faculty member, as changed. |
| Availability or preference-list replacement | The faculty member's availability or complete preference list. Distinguish ordinary windows and approved hard exclusions when policy delegates them separately. |
| Section edit | Registration, delivery/workload, teaching roster, room options, time options, or listing relationships for the affected section. Adding, removing, or retargeting a listing link checks authority over the affected primary activities as well as the edited listing. Overlap exceptions require roster and listing authority on the excluded endpoint and listing authority on the other. Department closures apply at each endpoint. |
| Assignment change | Placement of each affected activity, including an explicitly displaced activity. |
| Course or program edit | Catalog, ownership or offering-plan facet, program profile, or named curriculum rule. |
| Shared or administrative edit | The specific calendar, building, room, slot, group, department, role grant, delegation or control being changed. |

Under schema 10 a roster replacement with additions requires SectionRoster on the section. For a pure removal, either SectionRoster on the section or RemoveInstructor on every removed teaching assignment is sufficient. An allocation edit on a retained or new edge requires EditAllocation through the assignment’s faculty endpoint, including clearing an override. A new assignment uses the proposed faculty endpoint. A department closure suspends removal through that department and leaves the other department’s independent authority available. Term closure suspends ordinary removal through both paths. Removal ends the allocation automatically. Check these separately from any changed scheduling facets. New department chair assignments include both faculty actions. Peer editing and preexisting grants gain neither action automatically.

Creation checks the containing scope and initial facets. Deletion checks removal of the object. A transfer requires authority in both the source and destination scope. A rename authorizes changing the identity and any independently requested facet edits. Server-maintained reference rewrites preserve their other contents. Resolve dependent references in the final graph and use their pre-rename identities to evaluate committed policy. Administrative macro parameters bind the department, actors, allowed operations and resource types. Validate each generated policy against the supported schema before inserting it. The shared policy schema defines one Cedar action per mutation facet and uses typed natural-key entities. Named macros expand to relational bindings for validated permit and forbid templates.


Term bootstrap and accounts
---------------------------

A one-time local bootstrap creates the new term and first college administrator together. Authenticate subsequent imports and administrative actions. The Fall 2027 import takes Fall 2026 listings, instructors, catalog relationships and scheduled meetings as starting facts. Preserve the previous room and apply the [time-slot rules](time-slots.md) to retain each historical time in its tagged or exact domain. Preserve roomless and unscheduled offerings. Validate the eligible historical assignments as one placement. Report incompatible source facts and retain their eligibility evidence when withholding assignments. The resulting placement provides the baseline for calibrating constraints.

Provision every account with an explicit grant to change its own password once authenticated. The grant is stored under the account’s natural key and synchronized as a policy fact. Password verifiers and session credentials remain private. Creating faculty, singly or through import, creates the account and its grant in the same transaction. If the faculty member already has the bootstrap account, retain its credentials and grants. An unset password disables password login. A college administrator can create a collaborator account and grant it the college role in one policy change. The new account starts with its own password grant and an unset password. Setting the initial password is a separate authenticated credential operation.

Only a user acting as a college administrator may set, reset, or clear another account’s password. This authority is reserved to the college administrator role and cannot be delegated. Administrative reset or clear invalidates the target’s existing sessions. Scheduling locks do not affect authenticated self-service password changes.

For Fall 2027, college administrators will generate and distribute initial passwords to account holders. Keep credential material outside the synchronized term dataset. Revisit initial password provisioning for a later cycle.


Department controls and delegation
----------------------------------

Define Cedar actions for editing each input facet, committing placements, administering bounded grants, submitting a department, and reopening it. Give the administrator macros for common changes, such as opening peer editing or restricting faculty to their own preferences. Each macro changes named grants or forbids in one transaction. Display the affected actors, actions, resources and issuing authority before applying the change.

For delegated authority, record the grantee, issuing role, parent grant, allowable actions, resource scope, and whether further delegation is allowed. A chair can grant a colleague in another department a named activity or facet inside the chair’s delegable scope. A grant to teach or edit an activity carries only its specified actions. Editing another department’s activity requires a grant from an authority over that activity.

The faculty peer-editing and self-preference macros require AppointPeerEditor and AppointPreferenceEditor respectively on the department. New chair bundles include both. Check the committed source permit when issuing the appointment. Require an explicit source when more than one qualifies. These appointments grant no further appointment power. Losing the source cascades through the parent foreign key. An unrelated restriction on the issuer’s own scheduling edits does not suspend the recipient. The macros grant access while the named faculty member belongs to the named department. A transfer revokes those grants in the same transaction. A later return requires a new grant. Explicit delegations, including those issued to colleagues in another department, follow their own scope and provenance.

For direct grants with legacy delegation, validate the complete provenance graph before publication. Compile inherited scope conditions and applicable restrictions on each issuer into the child permit. Retain the issuer set for solver admission. A scheduling query never walks parent links. Require the issuer’s continuing delegable authority for the concrete action and target at that link. A child can narrow an exact-resource grant by adding a department condition. Scope containment uses the same rules for explicit grants and macro expansion. Check current restrictions on the issuer as well as those on the actor. Reject cycles. Accept an independently valid chain if its request also passes all applicable forbids. Use this evaluation for preview and save. A temporary closure suspends dependent grants while preserving chair settings. Permanent revocation removes dependent grants in the same transaction. Every root grant references its issuer’s college administrator role. Removing that role deletes grants rooted there and their descendants. A policy batch cannot leave a grant rooted in an absent administrator role. Reopening restores only grants whose authority still exists.

Department submission installs a college-enforced closure on the department’s scheduling edits and delegated administration. Authorize submission separately from reopening. Bind the closure to departmental authority and managed resources so an outside delegate cannot continue exercising the closed authority. A term-wide closure applies to every departmental editing context. An explicit college-admin acting role can perform college edits during either closure. Encode the scope on each forbid so it matches the intended acting contexts. A matching forbid always wins.


Fall 2027 operating cycle
-------------------------

| Stage | Permitted work and controls |
|-------|-----------------------------|
| Calibrate | College imports the reference placement, maintains shared rooms, tags and programs, and evaluates curriculum constraints against the reference timetable. |
| Department draft | Chairs add and remove faculty and sections, adjust workloads, and broaden eligibility within the department’s current room allocation. A chair can enable departmental peer editing temporarily, then withdraw it and allow only self-service preferences. Chairs with active placement rights can solve with other activities pinned. Protect placement scores on edited inputs so authorized input corrections can establish a new baseline. |
| Submit and audit | Each chair submits independently. College can reopen one department for corrections. College closes all departmental edits to audit flexibility, revise constraints, run a solve, review the resulting draft, and commit it. |
| Refine | Reopen departmental input edits against the visible placement so faculty can translate observed problems into constraints. Repeat submission, freeze and college solving as needed. |
| Limited placement editing | Open placement writes on managed activities and specifically delegated exceptions. Apply the protected-score and displacement rules in [Transactions](transactions.md). Manual moves and solver-generated drafts use the same commit. |
| Release rooms | Widen the allowed room set while retaining activity ownership and score restrictions. Room access permits choosing a room for an eligible activity. Occupancy is decided when the server serializes the commit. A newly conflicting claim is rejected for review. |
| Finalize | Freeze departmental changes. College makes final edits, verifies the accepted placement, and exports the report from that committed state for central scheduling. |

Check room permissions on concrete rooms introduced by a section edit, including rooms selected through tags. Changing shared room-tag membership requires authority over the room options of every activity whose prepared room set changes, including removals. Only newly introduced rooms require permission to specify that room. Changing a time-slot tag’s membership also requires time-option authority over the sections that select that tag. Keep permission to specify a room, permission to place an activity there, and permission to edit another activity occupying it independent. An activity may have a permitted room outside the original allocation after release. A solve limits new placements to permitted rooms and checks the resulting draft under ordinary transaction rules.


Personal placement delegation
-----------------------------

A PersonalPlacement grant includes editing the acting faculty member's own preference list. The holder can edit that list, place activities they teach within the grant's scope, or combine both in one transaction. Apply the personal limits to the whole transaction whenever it relies on PersonalPlacement. Other faculty lists, availability, teaching assignments and section options require their respective grants. Check ordinary eligibility, occupancy, room authority, explicit displacement, closures, forbids and the term's protected score policy.

Compare curriculum conflict and anti-conflict counts lexicographically in solver priority order, including unplaced activities at priority zero. Curriculum improvement is allowed. Only the acting faculty member's personal penalties may change. Any changed penalty attributed to another faculty member fails the check, including joint requests and changes that leave aggregate counts unchanged. Unattributed penalties outside the curriculum score must also stay equal. Evaluate the before and after placements against the same prepared criteria.


For a mixed transaction, prepare the authorized preference edits first and project the previous assignments onto those inputs. Apply the personal curriculum and individual penalty comparisons above to that projected placement and the proposed placement under the same edited objective. Apply the term's protected score policy as a separate check. Use the same semantics for manual editing, solver-assisted editing, review and commit.


Worker admission
----------------

Starting a solver run requires effective authority to move at least one activity inside the requested scope, as well as permission to use the requested solver settings. Check current closures and delegation. A user may voluntarily narrow a run to PersonalPlacement-compatible changes. An input-only grant permits ordinary draft review and cannot by itself reserve a solver. See the [solver integration contract](solver.md).


Meeting exceptions
------------------

Use `ManageMeetingJoin` on the designated department to bind existing ordinary meetings. Check membership against committed sections and the final graph. Dissolution and designation changes use the committed manager. Preserve independent placement, room, score, teaching and attendance checks. The chair bundle includes this authority.

College administrators can edit individual [meeting effects](meetings.md). Delegates need the ordinary facet permissions plus the applicable named action on each affected resource. Check removal against the old graph and introduction against the new graph. Validate actual effects on the server and in draft review. Standard department editing grants do not include these actions.

| Action                    | Scope and permitted effects                                                                                              |
|---------------------------|--------------------------------------------------------------------------------------------------------------------------|
| SupplementalInstruction   | Membership and meeting. One-hour SI, empty attendance, excluded contact minutes, ordinary student participation.            |
| SharedMeeting             | Membership and physical meeting. Share with ordinary student and contact participation. Explicit rosters confirm teachers. |
| ConcurrentTeaching        | Both meetings. Allow one named common instructor to overlap this pair and exclude one endpoint from preference scoring.     |
| ContainedMeeting          | Both meetings. Share a fixed room with the longer booking and waive the common instructor conflicts on the shorter one.    |

Keep reasons on exceptional memberships and individual pair permissions. Recheck fixed room, days, starts, lengths, blocks and common instructors during preparation for every contained pair. Neither a room waiver alone nor an unrelated availability override qualifies for a delegated contained meeting.


Department submission history
-----------------------------

Record each department submission and administrator reopening in the same transaction as the closure change. Retain department, actor, transition, timestamp and optional note. Reopening removes the closure while preserving any independent restrictions. A retry of the same transaction produces no duplicate entry.

The server records actual department transitions in commit order with the department and account names at the time, server UTC time and optional note. Retain the record across renames and deletions. History is visible to scheduling readers. Preview, rolled-back writes, repeated states and whole-term closures add no entries. Events live independently of the authorization state so the server timestamp does not alter the reviewed policy digest. Department term planning uses CourseOfferingPlan for requested counts, pools and course flags, FacultyProfile for faculty participation and SectionRegistration for historical enrollment.


Curriculum authority
--------------------

Use `CurriculumRule` for program conflict groups, student groups and named program anti-conflicts. Only a user acting as college administrator can create, edit or remove a priority-zero boost or anti-conflict. Protect the transitive membership of hard groups in both the old and new graphs. A reduction's unused priority field has no authority implications. Student groups always require a soft priority, including for administrators.


Room allocation
---------------

A room grants equal access to a set of departments. Empty means open to all. Resolve department from the physical meeting's owning registration. This is an additional check when introducing options. A nonadministrator needs ordinary section authority and `SpecifyRoom` on the concrete room. Outside the room's allocation, also require the delegable `OverrideRoomAllocation` on that room. Check the final department and allocation, including direct options, tag expansion and effective room domains transferred between departments. Renames preserve references and previous permissions. Existing choices survive allocation changes.

Use `AllocateRoom` to change a room's department list, including creating or removing a room with a nonempty allocation. Room identity, capacity and building edits use `Room`. Neither allocation nor override grants `PlaceInRoom`, displaces another meeting or changes solver scoring. College administrators can introduce options across departments.


Relationship scopes
-------------------

Authorization schema 10 retains a program name with optional conjunctive owning department and subject conditions. Storage binds the program record and any department with cascading foreign keys. An absent program predicate denotes a conventional term, department or exact resource target. An empty stored program subject means all subjects in a program scope. A nonempty subject must be one token.

Use [structural membership](relationships.md) from the committed graph. Derive subject from the original course code token before the first space. Check numbered membership and assignment selectors against their listing and physical meetings against their owner. Project curriculum groups under their program without a subject. Present Program and Subject as typed Cedar facts. Neither curriculum interest nor instruction is hierarchy containment. A changed curriculum affects subsequent requests at publication. A batch cannot create its own grant by adding a selector. Retain independent source and destination owner checks and all shared effects.

Children may add conditions. For a concrete child recheck every ancestor on that actual resource. An existing CurriculumRule grant covers both ProgramRequirements and ConflictPriority and its restrictions apply to both. Check the narrower action for each changed facet. Student requirements, selected courses, selected listings and group includes require ProgramRequirements. Soft priority changes require ConflictPriority. Other group fields, creation, removal and anti-conflicts retain CurriculumRule. Require all applicable actions on mixed replacements. Preserve transitive hard protection in both graphs.

SectionScheduling expands to SectionRoster, SectionDelivery, SectionRoomOptions and SectionTimeOptions. ProgramAdvising expands to ProgramRequirements and ConflictPriority. Persist the expanded individual grants. Cross-department teaching changes computed workload without conferring personnel authority. Ordinary room specification, exceptional meetings, placement, program definition and delegation remain separate decisions.


Dependent sessions
------------------

A local agent can authenticate with a short-lived opaque reference to a server-side dependent session. Bind it to one parent login and its acting context, expiry and optional delegated limits. The reference contains no grant or frozen permission set. Keep it private like any session credential. It creates no independently provisioned account.

Check the live parent session and current delegation on every protected operation, including at commit. The child may exercise the parent's current authority or a narrower subset. Reuse existing actions, resource scopes, restrictions, role checks and grant ancestry. A restricted session must satisfy both the parent decision and its current limits for every required action. Never fall back to unrestricted parent access when a referenced delegation disappears. Preserve rules excluding nondelegable operations.

Parent logout, expiry or revocation ends dependent access immediately. Changes to grants, restrictions and closures take effect without reissuing credentials. Stop delivery on affected protected streams when access ends. Revoking a child leaves its parent intact. Evaluate previews against current policy with the same limits. The server always rechecks. Speculative identities cannot establish a dependent session.


Issue a child for 1–1800 seconds. Omitting limits inherits the acting context. To narrow access, select existing named scheduling grants held by the account. Suppress administrator mode for restricted children. Keep the restriction flag even after all selected grants disappear. Cascading deletion removes bindings so reusing a grant name never restores access. Restricted children cannot administer policy or run solvers. All children exclude credential changes and child management. Store only token hashes and bind each child to its parent login with cascading deletion.


Named anti-conflicts
--------------------

Each named anti-conflict belongs to its program and uses the curriculum rule permission. Referencing a course or section grants no authority over it.
