Cedar authorization target
==========================

Accepted target, awaiting implementation. This document governs the transition from [schema 10](authorization.md). It supersedes conflicting rules there and in the linked domain specifications for the target only. Preserve existing protections, including independent transaction and score checks, wherever no change is specified. [Transition](authority-transition.md) describes implementation order, data conversion and acceptance tests.

The authoritative inputs are the scheduling facts, accounts, administrative state and policy configuration for one verified term. Cedar decides permissions. Marmot authenticates, identifies the effects of a transaction, supplies facts, enforces data invariants and requires every necessary decision. Role names have no intrinsic meaning to the evaluator.


Entity graph
------------

Project all committed objects into one immutable graph per verified root. Use distinct Cedar types, natural keys local to this term and unambiguous encoding of composite keys. Preserve typed named edges as attributes even where containment also applies. A parent means transitive membership. Never infer a particular ownership path from membership when multiple paths exist.

| Entity                                    | Direct parents       | Selected attributes and references                         |
|-------------------------------------------|----------------------|------------------------------------------------------------|
| Term                                      | None                 | Closed state                                               |
| Department                                | Term                 | Term, closed state                                         |
| Course                                    | Department           | Department, subject, programs, prerequisites, corequisites |
| Section                                   | Course               | Course, subject, programs, instructors, meetings           |
| Faculty                                   | Department           | Department, account if provisioned, teaching assignments   |
| Availability, Preferences                 | Faculty              | Faculty, referenced scheduling objects                     |
| TeachingAssignment                        | Section and Faculty  | Section, faculty, optional individual allocation           |
| Meeting                                   | One Section          | Section, optional join, attendance, participation, options |
| MeetingJoin                               | Member meetings      | Members, departments, manager, relation and reason         |
| Placement                                 | Meeting or join      | Activity, member patterns and room when placed             |
| Program                                   | Department           | Department, courses and sections of interest               |
| StudentGroup, ConflictGroup, AntiConflict | Program              | Program, selectors, includes or source and targets         |
| Building, RoomTag, TimeSlot, TimeSlotTag  | Term                 | Named classification and facility relationships            |
| Room                                      | Building             | Building, tags, allocated departments                      |
| User                                      | Optional user groups | Faculty if linked, account status                          |
| PolicyGroup                               | None                 | Members through principal membership                       |

Maintain the semantic relationships and inverses in [relationships](relationships.md), including effective attendance and curriculum evidence, with the identity changes below. Materialize subjects as typed references. Keep group inclusion, classification, allocation, teaching, curriculum interest, account links and meeting participation references distinct from inherited ownership. Cycles are allowed in references, never in containment. Use the same source for both directions and check all endpoints. Exclude private authentication material, search state, numerical scoring artifacts and per-request permission summaries.

A section derives its department solely from its course. Remove the independent field. A course transfer moves all its sections. Programs identify all three kinds of curriculum rule by kind, program and local name. A program may have multiple anti-conflicts for the same source. Preserve each rule's independent scoring and explanation. Neither endpoint owns the rule. Retain the existing structural curriculum discovery rules until explicitly revised.


Teaching and workload
---------------------

Store one TeachingAssignment per (section, faculty). Derive both roster views from these edges. A faculty member can teach without attending every meeting. An unscheduled section can carry assignments and workload.

Resolve the section total from its explicit override or its course default. Divide equally among the full roster, including instructors with overrides. Apply each individual override independently in credits. No redistribution, cap at the total or sum constraint. Preserve explicit zero and unknown separately. Never divide by zero. A known override stands even when the default is unknown. Keep existing nonteaching release and partial-total calculations. Meeting attendance, sharing, exclusions and placement never adjust credit.

For Dean review, report every explicit section or individual override, including explicit values equal to the default. Show the default, override, effective shares and resulting total, indicating unknown contributions. No score effect, approval step or additional cross-department lint for automatic changes.

| Operation           | Cedar resource     | Ordinary departmental authority                          |
|---------------------|--------------------|----------------------------------------------------------|
| AddInstructor       | Section            | Section department, proposed instructor in typed context |
| RemoveInstructor    | TeachingAssignment | Either endpoint's department                             |
| EditAllocation      | TeachingAssignment | Faculty home department only                             |
| EditSectionWorkload | Section            | Section department only                                  |
| EditFacultyWorkload | Faculty            | Faculty home department for bounds and releases          |

These are defaults for chair policy bindings. A roster replacement produces individual additions and removals. Retain allocations on surviving pairs. Reject duplicate edges. Adding with an explicit override also requires allocation authority on the faculty endpoint. Clearing an override on a retained edge is an allocation edit. Removal ends the assignment and its allocation. Compare net effects to prevent a delete and reinsert of the same pair from concealing an allocation edit. A chair's authority over one endpoint never conveys general edit rights on the other.


Meetings and placement
----------------------

Follow [meeting joins](meetings.md#meeting-joins-target). Give meetings and joins separate stable term-local positive integer identities, allocated by the server and never reused after committed deletion. Carry them losslessly across SQL, protocol and browser boundaries. Drafts use transaction-local references. Keep solver indices local. Section renames preserve IDs. Show ordinary schedules inline and describe joins by their participating sections.

Create one logical Placement per schedulable activity including unplaced activities. Key it by the typed reference to an unjoined Meeting or a MeetingJoin. A joined meeting references the join as an attribute. The join is a child of the member meetings. Never add the inverse containment edge. Membership in an ancestor department alone cannot authorize a joined placement or option edit.

The designated manager alone can create or dissolve a join across departments without other departments’ approval. On creation require authority over the proposed manager, verified as a participating department from committed sections. On dissolution check the committed manager. This does not authorize roster, workload or attendance edits.

For a standalone meeting derive scheduling authority from the owning section. For a join with one department derive that department. For multiple departments require an explicit participating manager. Retain the manager when adding members. If removal or course transfer would leave it unrepresented, require handoff in the same transaction unless dissolving the join. Never pick a replacement by ordering.

*   The manager controls placement of the entire join and the room and time options of every member, including members owned by other departments. Check options on the specific Meeting through its join reference. Check place and unplace on Placement through the activity. Use the manager for room allocation checks. Retain independent room privileges, displacement and score checks.
*   Handoff targets the committed MeetingJoin with destination Department in context. Require the current manager's authority or an acting college administrator. No destination approval. Reject no-ops and nonparticipants. Check existing participation and surviving participation in the candidate. A handoff grants no new privileges in that batch. Recheck effective room eligibility on transfer.
*   Attendance and participation edits target the member Meeting or its section on creation. Preserve [exception protections](authorization.md#meeting-exceptions), including affected endpoints and reasons. Scheduling authority never grants roster, workload or participation editing by implication.
*   Apply these decisions to previews, manual edits, solver mobility, pinned activities, accepted moves and final commits. Reconcile delegations with the management scope after handoff. A join change cannot bypass placement or option authority on either side of the change.


Snapshot and evaluation
-----------------------

Load accounts, policy facts and the complete scheduling graph together. Validate the Cedar schema, typed entities, policy set, linked bindings and all references before making the snapshot available. Publish the verified root, graph and policies as one unit. Never expose a candidate graph with old policies or a new policy set with stale facts.

Apply transaction or verified synchronization deltas to a private candidate. Invalidate both endpoints, inverse references, descendants and derived relations affected by additions, deletions, renames and transfers. Batch removals and replacements before computing final ancestry. Reuse unchanged data. A full projection is the correctness reference and an acceptable first implementation at publication time. No lazy population by query. Discard failed candidates. A writer must bind authorization to the actual committed base under serialization, including after a stale preview.

The decision function takes a borrowed prepared snapshot and a typed principal, action, resource and context. Constructing a request is allowed. Reading SQLite, decoding records, changing entities, linking policies, traversing issuer chains and preparing caller-specific policy sets during a check are forbidden. No actor-dependent fields in the graph. Share the evaluator between native and WASM. A client missing a verified snapshot may speculate but cannot claim a verified allow.

Use strict schema validation and schema-checked requests. Require Allow and no evaluation errors. Preserve determining policy IDs and distinguish explicit forbid, absence of a permit and evaluation failure. Reject invalid configurations before publication. Cedar skips individual erroneous policies, so checking diagnostics is essential. See [Cedar evaluation](https://docs.cedarpolicy.com/auth/authorization.html).


Actions and transaction boundary
--------------------------------

Use schema action groups for coherent responsibilities and concrete actions for requests. Specify valid principal, resource and context types per leaf. Preserve the distinct [schema 8 facets](authorization.md#mapping-edits-to-requests), except where refined here. Replace the special action coverage code with schema membership. Keep action groups independent of job titles. Adding a leaf to a group changes effective authority and requires a review of every binding to that group.

1.  Authenticate, resolve the live session and acting context, verify before-values and expand renames, cascades and displacements. Derive a deterministic list of required operations from the complete semantic difference. Ignore client claims about authorization, ownership and affected resources.
2.  Check existing edits and removals on committed identities. Authorize creation on the existing container with typed proposed references or scalar values. For nested creates use a declared create action on the nearest existing container for each protected facet. Never treat a newly asserted relation as existing authority. If an operation lacks such a mapping, reject it.
3.  Check both sides of transfers except for the explicit meeting handoff rule. Express incoming authority as an action on the existing destination. Bound proposed effects by the old authority and validate final structural constraints separately. Require independent checks for every changed facet, including explicit allocations, hard curriculum effects, exceptional participation and evictions.
4.  Evaluate under committed policy only. Preserve separate personal placement restrictions, hard constraints, review digests, score protection, retries and session limits. Authorizing policy edits in the same transaction cannot authorize its scheduling edits.
5.  Validate, persist and publish atomically using the [transaction contract](transactions.md). A rollback, failed preview or rejected policy change grants nothing. Local what-if edits remain possible without write authority. Protect server-side operations such as solver execution independently of saving results.

Request context carries authenticated session facts and operation arguments. Express administrator membership, faculty ownership, teaching, management, closures and curriculum predicates in Cedar. Do not pass computed permission booleans. A restricted dependent session must also satisfy its live ceiling. Preserve all applicable forbids and fail closed on missing authority. No role choice can elevate an unqualified account.


Policy configuration
--------------------

Keep one effective PolicySet per term. Give every policy a stable ID and provenance. Ship the schema, built-ins and versioned template catalog with both evaluators. Persist concrete bindings and configuration as verified facts. Use Cedar template links for principal and resource slots in policy heads. Slots cannot occur in conditions. For path-specific conditions use typed concrete UIDs in validated policies or specialize a template at configuration time. Never interpolate raw user input. [Cedar templates](https://docs.cedarpolicy.com/policies/templates.html)

*   Use explicit built-in protections for account operations, acting administrator mode, closures, exceptional operations and hard curriculum changes. Preserve private credentials and explicit self-service bindings. A matching forbid wins. Express any allowed exception inside the forbid. An ordinary withdrawal removes a permit.
*   Evaluate a closure on the authority actually exercised. A closed scheduling manager blocks ordinary placement through any delegate. A closed home department blocks its personnel edits. Keep distinct paths for independent authority, including removal through either open endpoint. A blanket forbid on every ancestor would incorrectly freeze the other path. Term closure still suspends all ordinary scheduling writes and appointments. Preserve submission history, reopening, password and administrator semantics.
*   A responsibility defines a reviewed set of templates, valid scope types and the actions needed to issue it. A role definition bundles responsibilities. An assignment binds a user or group and a scope. Expand to ordinary policies at configuration time. Direct bindings require no role. Separate provenance for identical effects allows either source to be revoked independently.
*   Named groups are optional principal collections. A chair title is never a schema type or a privileged string. Protect group membership and bundle definitions as changes to every affected permission. Prevent a group edit from bypassing appointment limits. Reserve unrestricted configuration and custom policy installation for college administration. Custom policies require the same schema, validation, reference tracking, audit and preview. Defer an interactive policy language editor.
*   Present responsibility, recipient, scope and effective changes. Show which policies explain access. Distinguish a removed grant from lost access when another permit survives. A default deny does not by itself identify a missing role.


Bounded appointments
--------------------

Separate exercising an operation from appointing someone to exercise it. Give each appointable responsibility an explicit appointment action on its scope, with recipient and relevant arguments in context. Evaluate an appointment against committed Cedar policy. Only emit the reviewed expansion for that action and scope. Never accept a client-supplied policy body, arbitrary action list or delegable flag through this path.

Record the exact issuing appointment authority and actor. Require evidence from the determining permits for the requested source. An ordinary appointment grants no appointment power. A person with independently issued appointment authority can use that source. Do not recursively evaluate the issuer's scheduling permissions. An ordinary restriction on an issuer's own editing does not implicitly revoke another person's appointment.

On loss or narrowing of appointment authority, revoke every dependent appointment that no longer qualifies under that source. Compute this at configuration or relevant graph update time, including group changes, scope transfers and lost eligibility. A replacement authority never silently adopts appointments. Temporary scheduling closures suspend use and preserve the appointments. Reopening restores surviving authority. Keep explicit cross-department appointments independent of local faculty membership. Preserve revocation on departure for local peer and self-service settings.

Before applying a revocation show affected recipients, responsibilities, scopes, dependent removals and surviving independent access. Bind confirmation to the reviewed effects and recompute under serialization. Require renewed review when effects change. Persist revocation and dependent removals together. Record actor, source, target, change and reason for inspection.
