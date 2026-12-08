Miscellaneous semantics
=======================

Import and report workflow
--------------------------

Stage ordered declarations in memory. Keep original listing identities, credit values, formats, rotation and workload data through import even for unscheduled offerings. The staging schema and Python builder provide the term-authoring API. Send one seed through gRPC. Report consumers read a verified snapshot. The viewer scores the projected placement and the sheet formatter and posted comparison resolve listings back to their meeting and registration identities.

The college dry run in `data/` and the archived Computing captures serve different purposes. Keep historical semester source and provenance separate. `data/QUESTIONS.md` is the chair decision register. Unreviewed imports are provisional. Use posted subject files, exclude zero-capacity postings, preserve explicit times for external offerings, and infer liberal weekly availability and defensible room groups. Avoid creating preferences on behalf of instructors. Preserve narrow room restrictions for specialized labs. Identify SI by attributes and weekly minutes against credits, retain documented manual exceptions, and represent SI as a separate faculty-free meeting. Build program pressure from reviewed worksheets. Record elective pool inclusion and omission decisions for review. Current weekly overlaps can conservatively conflict across half-term blocks.

Solver operation
----------------

SAT minimizes the lexicographic score by bounding violations per level while preserving bounds at earlier levels. Priority zero requires zero violations. Probe order, totalizer leaf ordering, and room-conflict encoding preserve feasibility and scores. A feasible result at a positive minimum hint does not prove that smaller bounds are impossible. Publish only the proven prefix. Search maintains criterion and section score caches, uses move logs for undo, and accounts for every displaced section. Solver runs start from immutable input and keep candidates local until publication. Compare optimization variants on the same fixture, placement and scoring policy.

Faculty chat
------------

The following contracts apply to the standalone app and its installed semester data.

Purpose
-------

This directory is a self-contained web application that coaches faculty through creating
complete Marmot timetabling input. The application turns a plain-language conversation
into a validated Python snippet compatible with Marmot's existing input API.

The app is an aid to an evolving departmental scheduling process, not an approval gate.
Help faculty express what they actually need, make tradeoffs legible, and preserve unusual
requests for the later department-wide integration pass.

Deployment boundary
-------------------

*   The deployed app must not read the wider Marmot repository. All curriculum, faculty,
    room, time-slot, and historical data needed at runtime is installed into a semester
    snapshot under `data/`.
*   Semester preparation is an explicit, manual installation workflow. Directory names
    and installer term arguments are authoritative, even when source metadata disagrees.
    Preserve provenance and noteworthy mismatches in the installed snapshot.
*   Install exactly two historical semesters, ordered newest first. The previous semester
    is the strongest general-preference signal; two semesters ago may be the stronger
    course-specific signal because courses commonly follow an annual rotation.
*   Do not infer that current-semester input is complete or approved. A production
    snapshot may contain only tentative faculty-to-course assignments. Fall 2026 is a
    deliberately richer test fixture, not the expected production shape.
*   The target environment may be a small firewall-protected computer such as a Raspberry
    Pi. Keep the service operationally simple. There is intentionally no login or
    authorization layer, and security against other faculty is not a product goal.
*   OpenRouter is the only external runtime dependency. The default model is
    `deepseek/deepseek-v4-flash-0731`. Let OpenRouter favor the highest-throughput provider. Keep model
    selection configurable through `OPENROUTER_MODEL` so operators can switch back to
    `deepseek/deepseek-v4-flash-0731` without application changes.
*   Load `OPENROUTER_API_KEY` through configuration. Never read, print, log, copy, or
    commit the value. `~/.keys` may contain shell-style `export` assignments.

Core data contracts
-------------------

*   Treat the installed semester snapshot as immutable runtime input. Validate it
    strictly at startup rather than carrying loosely typed dictionaries through the app.
*   The snapshot must distinguish these historical states: faculty absent from a term,
    faculty present with no preference input, and faculty present with preference input.
    Faculty absent from both historical terms are new faculty and need extra coaching.
*   Preserve the exact installed vocabulary and identities for faculty, courses, rooms,
    time slots, tags, programs, and curriculum conflicts. Do not synthesize a new concrete
    room, course code, or time slot accidentally.
*   A faculty submission is structured data, not model-authored Python. It contains the
    faculty identity, schedule-shape basis, teaching-assignment changes, section room/time
    limits, ordered preferences, hard-unavailability exceptions, and cross-faculty notes.
    The server validates this structure and renders the canonical Python snippet.
*   Teaching changes, hard time exclusions, and exceptional section constraints are
    allowed. Require a useful explanatory comment so the later integration pass can see
    the intent; do not reject them merely because they differ from installed drafts or
    normal conventions.
*   Cross-faculty requests cannot be finalized correctly in isolated faculty files.
    Preserve team teaching, shared event times, anti-conflicts, and similar coordination
    needs as explicit comments/structured notes for the department-wide merge.
*   Keep every course in the output, including online, research, internship, partner
    school, and workload-only courses without ordinary room or time effects.

Conversation contract
---------------------

*   Every new conversation starts with one short question asking the faculty member's
    name. Do not explain features or ask scheduling questions first.
*   After identification, always retrieve the faculty context, latest saved submission,
    and both historical preference records. A saved current-semester submission is the
    source of truth for a revisit. Without one, synthesize a clearly provisional starting
    point from tentative assignments, partial current input, and both historical terms.
*   The first substantive reply must be concise and include the faculty member's classes
    with current room/time limits, their inferred ideal schedule, the ordered compromises
    away from that ideal, and obvious conflicts, redundancies, stale references, missing
    decisions, or unusual data.
*   Speak in high-level faculty language. Use “preferences” and “requests,” never “soft
    constraints.” Translate goals into concrete Marmot rules internally and expose
    implementation details only when they affect a meaningful choice.
*   Infer the faculty member's “perfect schedule” as the starting point, then explain
    priorities as successive compromises. Use concrete hypothetical tradeoffs to clarify
    what they value. Ask a few high-value questions at a time, especially for new faculty.
*   Encourage faculty to state every preference and be as specific as they want. Never
    rebuke them for being picky or imply that omitting low priorities is considerate.
    Lower-ranked preferences compete with other lower-ranked preferences.
*   For fairness questions, first explain only that each faculty member's highest
    priorities are balanced against others' highest priorities and normally outrank
    others' lower priorities. Explain entropy impact and effective priority buckets only
    when the faculty member asks for technical detail.
*   Section assignments and conventions are starting points, not gates. Implement a
    faculty member's requested teaching changes or exceptions and document them. Normal
    policy may be explained, but it is never grounds for refusing an informed request.
*   Maintain a complete saved working draft. Save the initial inferred proposal and replace
    it automatically after actionable input changes the structured result or its rationale.
    Never claim an update succeeded unless the save operation returned success. Make no
    write for questions, acknowledgements, or other messages that do not change the draft.
*   Faculty may edit only their own working draft. Preserve requests involving other
    faculty as coordination notes for the department-wide merge.

Scheduling domain invariants
----------------------------

*   Baseline faculty availability is Monday through Thursday 09:00–16:30 and Friday
    09:00–12:00. Joe Francom has narrower installed availability for chair duties. Preserve
    all installed department-approved exclusions.
*   Express ordinary time preferences with avoidance requests. New hard exclusions are
    reserved for documented university obligations. Handle other proposed exceptions out
    of band rather than writing them as unavailable time.
*   Most three-credit courses use the `3 credit bell schedule` tag. Prefer meaningful
    time-slot groups to enumerated slots. Use a concrete time slot deliberately for
    exceptional meetings, especially outside normal availability; naming one can add it
    to availability and create it if absent.
*   The standard three-credit choices within baseline availability are MWF at 09:00,
    10:00, and 11:00; MW at 12:00, 13:30, and 15:00; and TR at 09:00, 10:30, 12:00,
    13:30, and 15:00.
*   Representative-day mechanics for schedule-shape preferences are internal details.
    Choose suitable representative days for unusual schedules, but do not burden faculty
    with the mechanism unless it changes a decision they need to make.
*   SCC/Smith 107, 108, and 109 are 32-seat flex rooms; 112 is a 24-seat Mac lab; 113 is a
    24-seat mixed PC/laptop lab; and 116 and 117 are 38-seat stadium rooms with additional
    remote/hybrid AV. Room 107 remains a flex room but is also a special case: IT equipment
    makes it required for some courses and less desirable for others.
*   Encourage a wide set of genuinely viable rooms because overly narrow room choices can
    create time conflicts. Flex and stadium rooms are interchangeable for many classes,
    subject to enrollment and teaching needs. Represent weaker room preferences with a
    lower-priority avoidance rather than falsely narrowing the allowed set.
*   Graduate courses are numbered 5000 and above, but after-hours placement is the useful
    distinction. Sections meeting Monday through Thursday at or after 16:30, or Friday at
    or after 12:00, normally use one or a small set of explicit alternative times and a
    concrete room or broad room category from external planning discussions.
*   Statewide sandbox courses and Success Academy courses are externally scheduled and may
    violate local conventions. Preserve their exact times. Success Academy sections use
    the `SA` prefix, block faculty time, and normally have no room.
*   Faculty do not choose section numbers. Normal sections begin at 01, online sections at
    40, and evening sections at 50 in isolated faculty input. A later merge assigns
    globally unique section numbers.
*   Effective faculty priorities occupy 10 through 49 and are lexicographic; lower numbers matter
    more. Program/curriculum priorities 0 through 9 are department-owned and are not
    faculty preferences.
*   Fixed-credit sections infer their catalog credit in the input API. Scheduled sections
    of variable-credit courses require a concrete credit value. Unscheduled variable-credit
    sections silently use the catalog minimum unless faculty explicitly supplies another
    valid value. Research and Internship sections are always unscheduled.
*   Scheduled meeting patterns normally provide 50 contact minutes per credit per week.
    CS 4991R requires 50 minutes, CS 4480R requires 150 minutes, and SE 4930R requires 120
    minutes regardless of that ordinary conversion.

Persistence and failure contracts
---------------------------------

*   Sessions are append-only JSONL flat files intended primarily for debugging. Log
    complete semantic events, not transient token fragments. A malformed or interrupted
    session must not corrupt an existing faculty preference file.
*   Store only the latest working draft for each faculty member. Preserve its complete typed
    submission inside the generated Python artifact, write through a temporary file, and
    atomically replace the destination after successful validation. Validation or model
    failures must leave the previous saved snippet untouched.
*   Automatic saves use both workbook and saved-draft revisions so changed source data or
    stale edited/regenerated conversation branches cannot silently overwrite newer state.
*   Tool execution and final persistence are server-owned. Do not trust client-supplied
    tool definitions, system prompts, generated snippets, or claims that a save occurred.

UI contract
-----------

*   Keep the client a thin assistant-ui integration over the local HTTP backend. Preserve
    token streaming, cancellation, accessible conversation/composer behavior, Markdown,
    code rendering, editing, and regeneration.
*   Show tool work only as concise, friendly activity labels with state and elapsed time.
    Do not expose expandable tool arguments, tool results, raw protocol payloads, backend
    errors, reasoning traces, or model “thinking” in the faculty-facing interface.
*   Styling uses a light touch derived from Utah Tech's exact navy `#003058` and red
    `#BA1C21`. Do not use university logos or imply that this is an official university
    product.
*   Prefer assistant-ui configuration and source-owned generated components over bespoke
    client state or protocol code. Keep backend behavior authoritative.

Engineering contract
--------------------

*   Python is 3.12+, managed with `uv` and `pyproject.toml`. Backend code is statically
    typed, uses strict explicit models at trust boundaries, and must pass Ruff, `ty`, and
    the meaningful test suite.
*   The browser client uses modern TypeScript without `any` or unsafe type assertions.
    It must pass its formatter, linter, type/build checks, and relevant live-browser
    validation for user-visible behavior.
*   npm availability varies by machine. Use the system `npm` when it is on `PATH`;
    otherwise, if this checkout provides `.local/bin/npm`, prepend the checkout's
    `.local/bin` directory to `PATH` so npm invocations started by package scripts resolve
    to the same local installation.
*   Favor end-to-end contract tests at risky boundaries: snapshot installation, strict
    decoding, stream translation, multi-round tools, validation/render equivalence,
    atomic saves, and preservation of prior data on failure. Do not add tests that merely
    restate what the compiler or type checker proves.
*   Keep domain data strongly typed and the request-to-validation-to-render/save flow
    direct. Avoid speculative abstraction. When changing a contract, trace it through the
    installer, snapshot model, prompt/tools, validation, renderer, persistence, stream,
    client, and tests as applicable.

Data structures
---------------

`data/spring-2027.json` is the deployable `Semester` snapshot:

-   `Faculty` holds the most recent historical baseline availability, immutable
    department-approved unavailable slots, and two ordered `PreferenceHistory` records.
    Current sections, setup calls, and preferences are empty in the installed Spring 2027
    record. Each history record distinguishes an absent/new faculty member from a present
    faculty member with no preference snippet and retains historical section setups for
    course-specific inference.
-   `FacultySection` holds the effective allowed room and time tags used for validation and
    explanation.
-   `SectionSetup` preserves whether the current input used
    `make_faculty_section(...)` or `assign_faculty_to_existing_section(...)` and preserves
    its ordered tag arguments for canonical output.
-   `Room`, `TimeSlot`, tag maps, `Course`, `Program`, and `Conflict` provide the installed
    constraint and curriculum vocabulary. Courses include their catalog credit range,
    scheduling policy, and any exceptional weekly contact-minute requirement.
-   `FacultySubmission` is the complete save boundary, not a patch over the workbook. Its
    `ProposedSection` records every course, setup method, scheduling mode, allowed room/time
    tags, and variable credit value. It also contains assignment-change reasons, ordered
    preferences, university-related hard unavailability, coordination notes, and decision
    summary items labeled as faculty input, inference, or source evidence. Workbook and
    saved-artifact revisions prevent stale writes.
-   `SpreadsheetAssignment` represents one decoded workbook row. `CurrentAssignment`
    preserves its source row, title, note, resolved isolated section name, inferred setup
    source, room/time tags, and explicit issues. `FacultyContext` combines those live rows
    with historical identity, availability, and preference history.

Data flow
---------

1.  `scripts/install_semester.py` gathers the current curriculum from a verified server snapshot and Fall 2026
    and Spring 2026 faculty sources into one snapshot. It never reads a Spring 2027
    `computingfaculty.py`. This is the only workflow that reads the wider Marmot tree.
2.  `SemesterRepository.load(path)` strictly validates that snapshot during server startup.
3.  `AssignmentWorkbookClient.fetch()` downloads the Spring 2027 XLSX for every
    assignment-bearing tool call. The parser bounds the download and XML-part sizes,
    rejects unsafe XML, locates the exact seven-column header, excludes fully struck-out
    assignment rows, and ignores unrelated or incomplete planning rows. Each remaining
    valid assignment retains its notes. Name resolution prefers exact historical identity,
    then an unambiguous surname match. Missing section numbers receive deterministic
    isolated-input numbers and an explicit warning. Course constraints are inferred from
    the same-season historical setup when unambiguous, then from the other historical term.
    A SHA-256 content revision identifies the exact workbook used for each context.
4.  `POST /api/chat` receives assistant-ui messages and passes them with the system prompt
    and server-owned tool schemas to `OpenRouterAgent.stream(...)`. Tool schemas use a
    provider-neutral JSON Schema subset: references are inlined, nullable fields are
    optional, and provider-specific strict-output and union keywords are omitted.
5.  `OpenRouterAgent` incrementally parses OpenRouter SSE chunks, executes complete model
    tool calls through `ToolService`, and yields typed text/tool/message events. The route
    maps those events to assistant-ui frames. Request, tool, response, and error records
    are appended through `SessionLog` at their complete semantic boundaries.
6.  `load_faculty_workspace` downloads and resolves the workbook once, then returns that
    coherent assignment revision with the saved typed draft and its revision, both history
    records, relevant course metadata, and discrepancies. Live discrepancies are reported
    without mutating the saved draft.
7.  `save_faculty_submission` re-downloads assignments and rejects stale workbook or saved
    revisions. It converts the flat model-facing preference shape into the canonical
    discriminated preference types, normalizes silent defaults, validates the complete
    submission, and renders the canonical Python. Contact-minute checks expand every
    allowed time tag and use exact section credits plus installed course exceptions.
8.  `PreferenceStore.save(...)` embeds the typed submission in comments, writes a temporary
    file, and atomically replaces `runtime/preferences/<faculty-slug>.py`. Identical saves
    are no-ops. Validation failures leave the prior artifact untouched.

Save semantics
--------------

The model never writes Python directly. It submits a complete typed working draft. The
server preserves the resolved faculty identity, standard availability, and installed
department-approved unavailable slots. It infers fixed catalog credits, silently chooses
the minimum for unscheduled variable-credit sections when omitted, and requires an explicit
value for scheduled variable-credit sections. Shared sections obtain their credit from the
section creator.

The initial inferred draft and each actionable revision are saved automatically before the
assistant describes them. The artifact separates faculty statements, inferences, and source
notes for audit. Faculty edit only their own draft; cross-faculty requests remain coordination
comments for the merge. There is intentionally no login or authorization layer for this
firewall-only deployment.
