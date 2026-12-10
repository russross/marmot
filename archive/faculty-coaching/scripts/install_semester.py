#!/usr/bin/env -S uv run -q --script
# /// script
# dependencies = ["protobuf"]
# ///

import argparse
import ast
import json
import sys
from collections.abc import Sequence
from contextlib import suppress
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Never


@dataclass(frozen=True)
class Interval:
    days: str
    start: str
    end: str


@dataclass(frozen=True)
class FacultySource:
    name: str
    department: str
    availability: list[Interval]
    section_setup: list["SectionSetup"]
    approved_unavailable_time_slots: list[str]
    current_preferences: str | None


@dataclass(frozen=True)
class SectionSetup:
    method: str
    name: str
    tags: list[str]


@dataclass(frozen=True)
class HistoricalInput:
    term: str
    faculty_source_path: Path


LEGACY_PREFERENCE_NAMES = {
    "DaysOff",
    "EvenlySpread",
    "NoRoomSwitch",
    "TooManyRooms",
    "GapTooShort",
    "GapTooLong",
    "ClusterTooShort",
    "ClusterTooLong",
}


def fail(message: str) -> Never:
    raise ValueError(message)


def call_name(node: ast.Call) -> str | None:
    match node.func:
        case ast.Attribute(attr=name):
            return name
        case ast.Name(id=name):
            return name
        case _:
            return None


def string_constant(node: ast.expr) -> str:
    match node:
        case ast.Constant(value=str(value)):
            return value
        case _:
            return fail(f"expected a string at line {node.lineno}")


def integer_constant(node: ast.expr) -> int:
    match node:
        case ast.Constant(value=int(value)):
            return value
        case _:
            return fail(f"expected an integer at line {node.lineno}")


def parse_interval(node: ast.expr) -> Interval:
    match node:
        case ast.Call(
            func=ast.Name(id="TimeInterval" | "Available"),
            args=[days, start, end, *_],
        ):
            return Interval(
                days=string_constant(days),
                start=string_constant(start),
                end=string_constant(end),
            )
        case _:
            return fail(f"expected TimeInterval at line {node.lineno}")


def parse_intervals(node: ast.expr, variables: dict[str, list[Interval]]) -> list[Interval]:
    match node:
        case ast.Name(id=name):
            try:
                return variables[name]
            except KeyError:
                return fail(f"unknown availability variable {name!r} at line {node.lineno}")
        case ast.List(elts=items):
            return [parse_interval(item) for item in items]
        case ast.BinOp(left=left, op=ast.Add(), right=right):
            return [
                *parse_intervals(left, variables),
                *parse_intervals(right, variables),
            ]
        case _:
            return fail(f"expected an availability list at line {node.lineno}")


def expand_preferences(
    nodes: list[ast.expr],
    variables: dict[str, list[ast.expr]],
) -> list[ast.expr]:
    expanded: list[ast.expr] = []
    for node in nodes:
        if not isinstance(node, ast.Starred) or not isinstance(node.value, ast.Name):
            expanded.append(node)
            continue
        try:
            expanded.extend(variables[node.value.id])
        except KeyError:
            fail(f"unknown preference variable {node.value.id!r} at line {node.lineno}")
    return expanded


def convert_legacy_preference(node: ast.expr) -> str:
    if not isinstance(node, ast.Call):
        return fail(f"expected a legacy preference call at line {node.lineno}")
    name = call_name(node)
    if name == "DaysOff" and len(node.args) == 2:
        days_off = integer_constant(node.args[0])
        priority = integer_constant(node.args[1])
        match days_off:
            case 0:
                return f"DoNotWantADayOff(priority={priority})"
            case 1:
                return f"WantADayOff(priority={priority})"
            case _:
                return fail(f"cannot convert DaysOff({days_off}) at line {node.lineno}")

    simple_names = {
        "EvenlySpread": "WantClassesEvenlySpreadAcrossDays",
        "NoRoomSwitch": "WantBackToBackClassesInTheSameRoom",
        "TooManyRooms": "WantClassesPackedIntoAsFewRoomsAsPossible",
    }
    if name in simple_names and len(node.args) == 1:
        priority = integer_constant(node.args[0])
        return f"{simple_names[name]}(priority={priority})"

    duration_names = {
        "GapTooShort": "AvoidGapBetweenClassClustersShorterThan",
        "GapTooLong": "AvoidGapBetweenClassClustersLongerThan",
        "ClusterTooShort": "AvoidClassClusterShorterThan",
        "ClusterTooLong": "AvoidClassClusterLongerThan",
    }
    if name in duration_names and len(node.args) == 2:
        minutes = integer_constant(node.args[0])
        priority = integer_constant(node.args[1])
        return f"{duration_names[name]}({minutes}, priority={priority})"
    return fail(f"cannot convert legacy preference {name!r} at line {node.lineno}")


def preference_snippet(
    *,
    source: str,
    statement: ast.Expr,
    call: ast.Call,
    faculty_name: str,
    preference_variables: dict[str, list[ast.expr]],
) -> str:
    preference_nodes = expand_preferences(call.args[2:], preference_variables)
    names = {
        name
        for node in preference_nodes
        if isinstance(node, ast.Call) and (name := call_name(node)) is not None
    }
    has_legacy_preferences = bool(names & LEGACY_PREFERENCE_NAMES)
    has_expansion = any(isinstance(node, ast.Starred) for node in call.args[2:])
    if not has_legacy_preferences and not has_expansion:
        snippet = ast.get_source_segment(source, statement)
        if snippet is None:
            fail(f"could not extract preferences for {faculty_name}")
        return snippet

    days_to_check = string_constant(call.args[1])
    if has_legacy_preferences:
        rendered = [convert_legacy_preference(node) for node in preference_nodes]
    else:
        rendered = [ast.unparse(node) for node in preference_nodes]
    lines = [f"db.faculty_preferences({faculty_name!r}, {days_to_check!r},"]
    lines.extend(f"    {preference}," for preference in rendered)
    lines.append(")")
    return "\n".join(lines)


def extract_faculty_source(path: Path) -> dict[str, FacultySource]:
    source = path.read_text(encoding="utf-8")
    module = ast.parse(source, filename=str(path))
    build_function = next(
        (
            node
            for node in module.body
            if isinstance(node, ast.FunctionDef) and node.name in {"build_faculty", "build"}
        ),
        None,
    )
    if build_function is None:
        fail(f"{path} has no build_faculty or build function")

    availability_variables: dict[str, list[Interval]] = {}
    preference_variables: dict[str, list[ast.expr]] = {}
    faculty: dict[str, FacultySource] = {}
    for statement in build_function.body:
        if isinstance(statement, ast.Assign) and len(statement.targets) == 1:
            target = statement.targets[0]
            if isinstance(target, ast.Name) and isinstance(statement.value, ast.List):
                preference_variables[target.id] = list(statement.value.elts)
                with suppress(ValueError):
                    availability_variables[target.id] = parse_intervals(
                        statement.value, availability_variables
                    )
            continue

        if not isinstance(statement, ast.Expr) or not isinstance(statement.value, ast.Call):
            continue
        call = statement.value
        name = call_name(call)
        if name == "make_faculty" and len(call.args) >= 3:
            faculty_name = string_constant(call.args[0])
            faculty[faculty_name] = FacultySource(
                name=faculty_name,
                department=string_constant(call.args[1]),
                availability=parse_intervals(call.args[2], availability_variables),
                section_setup=[],
                approved_unavailable_time_slots=[],
                current_preferences=None,
            )
            continue
        if name in {"make_faculty_section", "assign_faculty_to_existing_section"}:
            if len(call.args) < 2:
                continue
            faculty_name = string_constant(call.args[0])
            existing = faculty.get(faculty_name)
            if existing is None:
                continue
            tags = [string_constant(argument) for argument in call.args[2:]]
            existing.section_setup.append(
                SectionSetup(method=name, name=string_constant(call.args[1]), tags=tags)
            )
            continue
        if name != "faculty_preferences" or len(call.args) < 2:
            continue

        faculty_name = string_constant(call.args[0])
        existing = faculty.get(faculty_name)
        if existing is None:
            continue
        snippet = preference_snippet(
            source=source,
            statement=statement,
            call=call,
            faculty_name=faculty_name,
            preference_variables=preference_variables,
        )
        approved_unavailable_time_slots = [
            string_constant(preference.args[0])
            for preference in call.args[2:]
            if isinstance(preference, ast.Call)
            and call_name(preference) == "UnavailableTimeSlot"
            and len(preference.args) == 1
        ]
        faculty[faculty_name] = FacultySource(
            name=existing.name,
            department=existing.department,
            availability=existing.availability,
            section_setup=existing.section_setup,
            approved_unavailable_time_slots=approved_unavailable_time_slots,
            current_preferences=snippet,
        )
    return faculty


def build_snapshot(
    *,
    endpoint: str,
    current_assignment_source: str,
    historical_inputs: Sequence[HistoricalInput],
    term: str,
) -> dict[str, object]:
    if len(historical_inputs) != 2:
        fail("exactly two historical faculty inputs are required")
    historical_terms = [historical.term for historical in historical_inputs]
    if len(set(historical_terms)) != 2:
        fail("historical faculty input terms must be distinct")

    historical_sources = [
        (historical, extract_faculty_source(historical.faculty_source_path))
        for historical in historical_inputs
    ]

    sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "data"))
    from snapshot import read_snapshot

    root, inputs, _ = read_snapshot(endpoint)
    if not inputs["term"]:
        fail("server has no term")
    room_tags = {tag.name: list(tag.rooms) for tag in inputs["room_tag"]}
    time_slot_tags = {tag.name: list(tag.slots) for tag in inputs["slot_tag"]}

    faculty_payload: list[dict[str, object]] = []
    faculty_names = sorted(
        {name for _, historical_source in historical_sources for name in historical_source}
    )
    for name in faculty_names:
        baseline = next(source[name] for _, source in historical_sources if name in source)
        faculty_payload.append(
            {
                "name": name,
                "department": baseline.department,
                "availability": [asdict(interval) for interval in baseline.availability],
                "sections": [],
                "section_setup": [],
                "approved_unavailable_time_slots": (baseline.approved_unavailable_time_slots),
                "current_preferences": None,
                "preference_history": [
                    {
                        "term": historical.term,
                        "faculty_present": name in source,
                        "preferences": (
                            source[name].current_preferences if name in source else None
                        ),
                        "section_setup": (
                            [asdict(section) for section in source[name].section_setup]
                            if name in source
                            else []
                        ),
                    }
                    for historical, source in historical_sources
                ],
            }
        )

    programs = []
    for program in inputs["program"]:
        conflicts = [
            {
                "name": group.name,
                "priority": (None if group.reduction == 10 else group.reduction)
                if group.HasField("reduction") else group.priority,
                "mode": "reduce" if group.HasField("reduction") else "boost",
                "members": [*group.courses, *group.sections],
                **({"includes": list(group.includes)} if group.includes else {}),
            }
            for group in inputs["conflict_group"] if group.program == program.name and group.department == program.department
        ]
        programs.append({"name": program.name, "department": program.department, "conflicts": conflicts})

    courses = []
    for course in inputs["course"]:
        if not course.HasField("minimum_credits") or not course.HasField("maximum_credits"):
            fail(f"catalog credit range missing for {course.code}")
        courses.append({
            "code": course.code,
            "department": course.department,
            "name": course.title,
            "minimum_credit_hours": course.minimum_credits,
            "maximum_credit_hours": course.maximum_credits,
            "scheduling_policy": (
                "never_scheduled" if "Research" in course.title or "Internship" in course.title
                else "externally_scheduled" if course.code.startswith("SA ")
                else "section_defined"
            ),
            "contact_minutes_override": {"CS 4991R": 50, "CS 4480R": 150, "SE 4930R": 120}.get(course.code),
        })

    return {
        "term": term,
        "historical_terms": historical_terms,
        "provenance": {
            "database": f"{endpoint} at {root}",
            "current_assignment_source": current_assignment_source,
            "historical_faculty_sources": [
                {"term": historical.term, "faculty_source": str(historical.faculty_source_path)}
                for historical in historical_inputs
            ],
            "note": (
                f"Scheduling snapshot term: {inputs['term'][0].name}. "
                "Current assignments are downloaded when backend tools run."
            ),
        },
        "faculty": faculty_payload,
        "rooms": [{"name": room.name, "capacity": room.capacity} for room in inputs["room"]],
        "room_tags": room_tags,
        "time_slots": [
            {"name": slot.name, "days": "".join(day for bit, day in enumerate("MTWRFSU") if slot.days & (1 << bit)),
             "start_minutes": slot.start, "duration_minutes": slot.duration}
            for slot in sorted(inputs["slot"], key=lambda item: ((item.days & -item.days), item.start, item.duration, item.name))
        ],
        "time_slot_tags": time_slot_tags,
        "courses": courses,
        "programs": programs,
    }


def parser() -> argparse.ArgumentParser:
    result = argparse.ArgumentParser(description="Install a Marmot semester snapshot")
    result.add_argument("--endpoint", required=True, help="scheduling server URL")
    result.add_argument("--current-assignments", required=True)
    result.add_argument("--previous-faculty", required=True, type=Path)
    result.add_argument("--older-faculty", required=True, type=Path)
    result.add_argument("--term", required=True)
    result.add_argument("--previous-term", required=True)
    result.add_argument("--older-term", required=True)
    result.add_argument("--output", required=True, type=Path)
    return result


def main(argv: Sequence[str] | None = None) -> None:
    args = parser().parse_args(argv)
    snapshot = build_snapshot(
        endpoint=args.endpoint,
        current_assignment_source=args.current_assignments,
        historical_inputs=(
            HistoricalInput(
                term=args.previous_term,
                faculty_source_path=args.previous_faculty,
            ),
            HistoricalInput(
                term=args.older_term,
                faculty_source_path=args.older_faculty,
            ),
        ),
        term=args.term,
    )
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(
        json.dumps(snapshot, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError) as error:
        raise SystemExit(f"install_semester: {error}") from None
