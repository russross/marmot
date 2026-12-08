Authorization
=============

**Target.** All scheduling data is readable by every scheduling user. Cedar governs mutations to scheduling facts and mutations to authorization controls. The current server accepts unrestricted commits. Client inspection scopes are provisional editing aids.

Requests and resources
----------------------

Use the authenticated user as principal. Bind the selected acting role to a role grant verified for that user. A request identifies one typed action, resource and typed context. Derive these from the logical edit, committed identities and server-known term. A resource addresses an editable facet in [the input graph](input.md), one activity placement, or a named administrative control. Renaming a record must preserve or explicitly migrate its grants. Removing and recreating an identity must not inherit obsolete grants.

For a faculty list, represent the owner and department as typed relationships. For a placement, identify the shared primary activity, its managing department, any explicit additional managers, and its assigned instructors. Group policies by entity membership or action groups in the schema. Curriculum interest and visibility alone convey no management authority. Program delegation and faculty affiliation are independent.

Policy representation and administration
---------------------------------------

Persist schema version, static policies, templates, links and their bindings, policy IDs and provenance, role assignments and delegation facts in the term database. Replicate the effective policy inputs at the same verified root as scheduling data. Derive entity facts such as instructor assignments from the canonical scheduling graph. Credential verifiers and session secrets stay server-private. Native and WASM evaluators use the same pinned Cedar version, schema, entity projection and request construction.

Authorize each administration macro on its bounded resource under committed policy. For example, a college administrator grants a chair authority to open or close self-service preference editing in Computing. Opening it installs a validated permit scoped to the acting faculty member's own list in Computing. Withdrawing the opening removes that macro's policy by ID. Freezing edits installs a forbid on the specified scope. Keep control over existing settings and authority to change settings independently expressible. Apply each macro's resulting policy changes atomically. A chair can invoke only macros and scopes granted to that chair.

Evaluation
----------

A matching permit is required. Any matching forbid overrides every permit. Policy ordering and organizational rank do not resolve conflicting results. Cedar skips policies that produce evaluation errors and returns diagnostics. Marmot requires a validated schema and policy set and rejects a mutation on evaluation error. Validate policy changes before publication. The server independently authorizes the entire write set at commit under the prior committed authority. Reading a dependency for score calculation grants no ability to write it. The client previews the same decision for its own verified root. See [Cedar authorization semantics](https://docs.cedarpolicy.com/auth/authorization.html).

Mapping edits to requests
-------------------------

Use the semantic difference between the committed and proposed records to construct requests. All changed facets in one RPC replacement require authorization. Context identifying a removed instructor, old department or destination is derived from the compared values.

| Concrete mutation | Resources addressed |
|-------------------|---------------------|
| Faculty edit | Profile/contact, administrative identity, affiliation, or workload range for that faculty member, as changed. |
| Availability or preference-list replacement | The faculty member's availability or complete preference list. Distinguish ordinary windows and approved hard exclusions when policy delegates them separately. |
| Section edit | Registration, delivery/workload, teaching roster, room options, time options, or listing relationships for the affected section. Cross-list edits identify the affected primary activity. |
| Assignment change | Placement of each affected activity, including an explicitly displaced activity. |
| Course or program edit | Catalog, ownership or offering-plan facet, program profile, or named curriculum rule. |
| Shared or administrative edit | The specific calendar, building, room, slot, group, format, department, role grant, delegation or control being changed. |

Creation checks the containing scope and initial facets. Deletion checks removal of the object. A transfer requires authority in both the source and destination scope. A rename authorizes changing the identity and any independently requested facet edits. Server-maintained reference rewrites preserve their other contents. Administrative macro parameters bind the department, actors, allowed operations and resource types. Validate each generated policy against the supported schema before inserting it. The concrete Cedar namespace, policy template catalog and persistence encoding remain sprint design work.
