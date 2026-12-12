#!/usr/bin/env python3

import csv
import json
import re
import runpy
import subprocess
import sys
from collections import Counter, defaultdict
from dataclasses import dataclass
from itertools import combinations
from pathlib import Path
from typing import Any, TypedDict

from bell import Pattern, pattern_for, read_bell

DATA = Path(__file__).resolve().parent
DAYS = "MTWRFSU"
EXCLUDED_SUFFIX_LETTERS = frozenset("DFIJKQSVXZ")



class Meeting(TypedDict):
    section: str
    slot: str
    room: str | None


@dataclass(frozen=True)
class Slot:
    days: str
    start: int
    duration: int

    @property
    def name(self) -> str:
        return f"{self.days}{self.start // 60:02}{self.start % 60:02}+{self.duration}"

    @property
    def weekly_minutes(self) -> int:
        return len(self.days) * self.duration

    @property
    def band(self) -> str:
        if self.start < 540:
            return "early"
        if self.start >= 1080:
            return "evening"
        if "F" in self.days and self.start + self.duration > 720:
            return "outside"
        if any(day in self.days for day in "SU"):
            return "outside"
        if self.start + self.duration > 990:
            return "late"
        return "core"

    def overlaps(self, other: "Slot") -> bool:
        return (bool(set(self.days) & set(other.days))
                and self.start < other.start + other.duration
                and other.start < self.start + self.duration)

    def record(self) -> dict[str, str | int]:
        return dict(name=self.name, days=sum(1 << DAYS.index(day) for day in self.days),
                    start=self.start, duration=self.duration)


def clock(value: str) -> int:
    if not re.fullmatch(r"[0-9]{4}", value) or int(value[2:]) >= 60:
        raise ValueError(f"invalid time {value!r}")
    return int(value[:2]) * 60 + int(value[2:])


def slot_named(name: str) -> Slot:
    match = re.fullmatch(r"([MTWRFSU]+)([0-9]{4})\+([0-9]+)", name)
    if not match:
        raise ValueError(f"invalid slot {name}")
    days, start, duration = match.groups()
    slot = Slot(days, clock(start), int(duration))
    if days != "".join(day for day in DAYS if day in days) or slot.duration <= 0 or slot.start + slot.duration > 1440:
        raise ValueError(f"invalid slot {name}")
    return slot


def meeting(row: dict[str, str]) -> tuple[str, str, str, str, str]:
    return row["Days"], row["Beg Time"], row["End Time"], row["Bldg"], row["Rm"]


def meeting_slot(value: tuple[str, str, str, str, str]) -> Slot | None:
    days, start, end, _, _ = value
    if not any((days, start, end)):
        return None
    return slot_named(f"{days}{start}+{clock(end) - clock(start)}")


def person_name(row: dict[str, str]) -> str:
    return f"{row['Fname']} {row['Lname']}".strip()


def section_code(row: dict[str, str]) -> str:
    return f"{row['Subject']} {row['Course']}-{row['Section']}"


def section_block(code: str) -> str:
    match = re.fullmatch(r"[0-9]+([AB])", code.rsplit("-", 1)[-1])
    return match[1] if match else ""


def read_json(name: str) -> Any:
    return json.loads((DATA / name).read_text())


def plan() -> dict[str, Any]:
    extractor = runpy.run_path(str(DATA / "courseleaf" / "extract"))
    captured = [extractor["read_course"](path) for path in sorted((DATA / "courseleaf").glob("*/*.xml"))]
    if not captured:
        raise ValueError("CourseLeaf capture is empty")
    renumberings = extractor["renumberings"](captured)
    excluded = {row["code"] for row in captured if not extractor["include_course"](row)}

    def update_codes(value: Any) -> Any:
        if isinstance(value, str):
            if "," in value:
                return ",".join(update_codes(part) for part in value.split(","))
            for previous, current in renumberings.items():
                if value == previous or value.startswith(previous + "-"):
                    return current + value[len(previous):]
            return value
        if isinstance(value, list):
            return [update_codes(item) for item in value]
        if isinstance(value, dict):
            return {update_codes(key): update_codes(item) for key, item in value.items()}
        return value

    records = update_codes(read_json("curated.json"))
    prefixes = records.pop("prefixes")
    projection_process = subprocess.run(
        [sys.executable, str(DATA / "courseleaf" / "project-requisites")],
        input=json.dumps(captured), text=True, capture_output=True, check=False,
    )
    if projection_process.returncode:
        raise ValueError(f"CourseLeaf requisite projection requires review: {projection_process.stdout} {projection_process.stderr}")
    projection = json.loads(projection_process.stdout)
    catalog: dict[str, dict[str, Any]] = {}
    for item in captured:
        if not extractor["include_course"](item):
            continue
        item = extractor["planning_course"](item)
        code = item["code"]
        fields = item["fields"]
        credits = re.fullmatch(r"(\d*\.?\d+)(?:-(\d*\.?\d+))?", fields.get("credits", ""))
        if not credits:
            raise ValueError(f"{code}: unrecognized credit hours {fields.get('credits')!r}")
        edges = projection.get(code, {})
        catalog_course: dict[str, Any] = dict(
            code=code, department=prefixes[fields["subject"]],
            prerequisites=sorted(set(edges.get("prerequisites", []) + edges.get("scheduling_amendments", []))),
            corequisites=edges.get("corequisites", []),
            minimum_credits=float(credits[1]), maximum_credits=float(credits[2] or credits[1]),
        )
        catalog[code] = catalog_course
        contact = fields.get("contact_hours", "")
        match = re.fullmatch(r"(\d*\.?\d+)(?:-(\d*\.?\d+))?", contact)
        if contact and not match:
            raise ValueError(f"{code}: unrecognized contact hours {contact!r}")
        workload = fields.get("workload", "")
        if workload and not re.fullmatch(r"\d*\.?\d+", workload):
            raise ValueError(f"{code}: unrecognized workload {workload!r}")
        classification = fields.get("Course Enrollment Classification:", "")
        classification_match = re.match(r"(C-\d+|S-\d+|SV)\b", classification)
        if classification and not classification_match:
            raise ValueError(f"{code}: unrecognized enrollment classification {classification!r}")
        delivery = fields.get("Course Delivery Method:", "")
        deliveries = {"": None, "N/A": "not_applicable", "In-person Only": "in_person", "Online Only": "online", "In-person and Online": "in_person_and_online"}
        if delivery not in deliveries:
            raise ValueError(f"{code}: unrecognized delivery method {delivery!r}")
        required = fields.get("req_course", "")
        if required not in ("", "Yes", "No"):
            raise ValueError(f"{code}: unrecognized required-course value {required!r}")
        rotation = fields.get("rotation", "")
        parts = re.findall(r"(Fall|Spring|Summer) \((every|even|odd)\)", rotation)
        if rotation and rotation != "Hiatus" and " ".join(f"{term} ({frequency})" for term, frequency in parts) != rotation:
            raise ValueError(f"{code}: unrecognized rotation {rotation!r}")
        schedule = fields.get("Schedule Type:", "")
        catalog_course.update(
            title=fields["long_title"], short_title=fields.get("short_title") or None, description=fields.get("description") or None,
            workload_credits=float(workload) if workload else None,
            minimum_contact_hours=float(match[1]) if match else None,
            maximum_contact_hours=float(match[2] or match[1]) if match else None,
            schedule_type=re.sub(r"[^a-z0-9]+", "_", schedule.lower()).strip("_") or None,
            enrollment_classification=classification_match[1] if classification_match else None,
            delivery_method=deliveries[delivery], required_course=(required == "Yes") if required else None,
            rotations=[term.lower() for term, _ in parts],
            rotation_details=[f"{term.lower()}_{frequency}" for term, frequency in parts],
            rotation_hiatus=(rotation == "Hiatus") if rotation else None,
        )
    external_department = "Non-CSET Departments"
    if not any(row["name"] == external_department for row in records["department"]):
        records["department"].append(dict(name=external_department))
    for course in read_json("external-courses.json"):
        if course["code"] not in catalog:
            catalog[course["code"]] = dict(**course, department=external_department, prerequisites=[], corequisites=[])
    overrides = update_codes(read_json("overrides.json"))
    bell = read_bell()
    issues: dict[str, list[str]] = defaultdict(list)
    sections: dict[str, list[dict[str, str]]] = defaultdict(list)
    people: dict[str, list[dict[str, str]]] = defaultdict(list)
    with (DATA / "fall2027-seed.csv").open(encoding="utf-8-sig", newline="") as source:
        for raw in csv.DictReader(source):
            row = {key: value.strip() for key, value in raw.items()}
            if row["Subject"] not in prefixes or row["Active or Cncld"] != "A":
                continue
            # Spreadsheet exports can strip the leading zero from Math course numbers.
            if row["Subject"] == "MATH" and row["Course"] in {"900", "980"}:
                row["Course"] = row["Course"].zfill(4)
            historical_course = f"{row['Subject']} {row['Course']}"
            if historical_course in renumberings:
                row["Course"] = renumberings[historical_course].split()[1]
            elif historical_course in excluded:
                issues["excluded course sections"].append(section_code(row))
                continue
            suffix = re.search(r"[A-Z]+$", row["Section"])
            if suffix and EXCLUDED_SUFFIX_LETTERS.intersection(suffix.group()):
                continue
            code = section_code(row)
            expected_block = {"6": "A", "7": "B"}.get(row["Session"], "")
            if expected_block != section_block(code):
                issues["section block disagrees with Argos session"].append(f"{code}: session={row['Session']}")
            sections[code].append(row)
            if row["Fac ID"]:
                people[row["Fac ID"]].append(row)

    faculty = {row["name"]: row for row in records["faculty"]}
    curated_names = {name.casefold(): name for name in faculty}
    names: dict[str, str] = {}
    claimed: dict[str, str] = {}
    for employee, rows in sorted(people.items()):
        observed = Counter(person_name(row) for row in rows if person_name(row))
        raw_name = overrides["faculty_names"].get(employee) or (observed.most_common(1)[0][0] if observed else "")
        name = curated_names.get(raw_name.casefold(), raw_name)
        if not name or name in claimed:
            issues["faculty identity"].append(f"{name or '(missing name)'} on {section_code(rows[0])}")
            continue
        counts = Counter(prefixes[code.split()[0]] for code in {section_code(row) for row in rows})
        top = counts.most_common()
        department = overrides["faculty_departments"].get(employee) or faculty.get(name, {}).get("department")
        if not department and (len(top) == 1 or top[0][1] > top[1][1]):
            department = top[0][0]
        if department not in prefixes.values():
            issues["faculty department"].append(f"{name}: {dict(counts)}")
            continue
        names[employee] = name
        claimed[name] = employee
        faculty[name] = dict(faculty.get(name, {}), name=name, department=department, employee_number=employee)

    def instructor_ids(rows: list[dict[str, str]]) -> set[str]:
        return {row["Fac ID"] for row in rows if row["Fac ID"]}

    rooms = {row["name"].upper(): row["name"] for row in records["room"]}
    borrowed_rooms: set[str] = set(overrides["borrowed_rooms"])
    if unknown := borrowed_rooms.difference(rooms.values()):
        raise ValueError(f"unknown borrowed rooms: {', '.join(sorted(unknown))}")
    slots = {row["name"]: row for row in records["slot"]}
    tags = {row["name"]: row for row in records["slot_tag"]}
    for name, members in bell["tags"].items():
        if not members or len({slot_named(member).weekly_minutes for member in members}) != 1:
            raise ValueError(f"inconsistent weekly minutes in {name}")
        tags[name] = dict(name=name, slots=members)
    for name in (*bell["exact"], *(member for members in bell["tags"].values() for member in members)):
        slots[name] = slot_named(name).record()

    for code, patch in overrides["courses"].items():
        catalog[code] = dict(catalog.get(code, {}), **patch, code=code)
    schedule_types = {
        "LEC": "lecture", "LBC": "lab_with_credit", "LAB": "lab_no_credit",
        "INV": "individualized_instruction", "LEL": "combined_lecture_lab", "INT": "internship",
        "SGP": "small_group", "PRA": "practicum", "STU": "studio",
    }
    delivery_methods = {"P": "in_person", "I": "online"}
    for rule in bell["rules"]:
        if "default_core" in rule and rule["default_core"] not in rule["tags"].get("core", []):
            raise ValueError(f"invalid core default {rule['default_core']}")
        for band, options in rule["tags"].items():
            covered: set[str] = set()
            for tag in options:
                for name in bell["tags"][tag]:
                    if name in covered:
                        raise ValueError(f"{tag}: ambiguous mapping for {name}")
                    covered.add(name)
                    member = slot_named(name)
                    if member.band != band or member.weekly_minutes != rule["minutes"]:
                        raise ValueError(f"{tag}: {name} does not match the {band} rule")
    core_tags = {tag for rule in bell["rules"] for tag in rule["tags"].get("core", [])}
    for room_name, tag in bell["room_defaults"].items():
        if room_name not in rooms.values() or tag not in core_tags:
            raise ValueError(f"invalid room default {room_name}: {tag}")

    def eligibility(code: str, slot: Slot, rule: Pattern, context: str) -> tuple[list[str], list[str]]:
        override = overrides["section_tags"].get(code)
        if override:
            if (override not in tags or slot.name not in tags[override]["slots"]
                    or any(slot_named(member).weekly_minutes != slot.weekly_minutes for member in tags[override]["slots"])):
                raise ValueError(f"{code}: override tag {override} does not consistently cover {slot.name}")
            return [], [override]
        for tag in rule["tags"].get(slot.band, []):
            if slot.name in tags[tag]["slots"]:
                return [], [tag]
        expected = rule["minutes"]
        if "course" in rule and not rule["tags"] and expected == slot.weekly_minutes:
            return [slot.name], []
        reason = ("weekly minute mismatch" if expected is not None and slot.weekly_minutes != expected
                  else "no covering tag" if rule["tags"] else "no bell rule")
        issues[reason].append(f"{code} {slot.name} {slot.band} {slot.weekly_minutes} min (expected {expected}) {context}")
        return [slot.name], []

    si_rule = pattern_for(bell["rules"], "", "si", 1, 0, None)
    observations: dict[str, dict[str, Any]] = {}
    inputs: dict[str, dict[str, Any]] = {}
    assignments: dict[str, Meeting] = {}
    cross_candidates: dict[tuple[str, str, str], list[str]] = defaultdict(list)
    for code, rows in sorted(sections.items()):
        first = rows[0]
        number = re.fullmatch(r"([0-9]{2})[A-Z]*", first["Section"])
        if number:
            numeric = int(number[1])
            starts = sorted({row["Beg Time"] for row in rows if row["Beg Time"]})
            if 40 <= numeric <= 49 and (starts or any(
                (row["Campus"], row["Crse Del Type"]) != ("O01", "I") for row in rows
            )):
                issues["online numbering exceptions"].append(
                    f"{code}: campus={first['Campus']} delivery={first['Crse Del Type']} starts={', '.join(starts) or 'none'}"
                )
            if 50 <= numeric <= 59 and (not starts or starts[0] < "1800"):
                label = "evening numbering, 17:00–17:59" if starts and starts[0] >= "1700" else "evening numbering exceptions"
                issues[label].append(f"{code}: {', '.join(starts) or 'no meeting time'}")
        hurricane = bool(re.fullmatch(r"[0-9]+H", first["Section"]))
        course = code.rsplit("-", 1)[0]
        department = prefixes[first["Subject"]]
        historical_credits = float(first["Credits"])
        if course not in catalog:
            issues["catalog fallback"].append(course)
            catalog[course] = dict(code=course, title=first["Title"], department=department)
        baseline = catalog[course]
        kind = schedule_types.get(first["LEC or Oth"])
        delivery = delivery_methods.get(first["Crse Del Type"])
        for field, value in (("LEC or Oth", kind), ("Crse Del Type", delivery)):
            if first[field] and value is None:
                issues["unmapped Argos code"].append(f"{code}: {field}={first[field]}")
        contact = float(first["Contact Hrs"]) if first["Contact Hrs"] else None
        workload = float(first["WLF"]) if first["WLF"] else None
        fixed_hours = baseline.get("minimum_contact_hours") if baseline.get("minimum_contact_hours") == baseline.get("maximum_contact_hours") else None
        hours = contact if contact is not None else fixed_hours
        kind = kind or baseline.get("schedule_type") or ""
        pattern = pattern_for(bell["rules"], course, kind, hours, historical_credits, baseline.get("enrollment_classification"))
        credits = None if historical_credits == baseline.get("minimum_credits") == baseline.get("maximum_credits") else historical_credits
        grouped: dict[tuple[str, str, str, str, str], list[dict[str, str]]] = defaultdict(list)
        for row in rows:
            grouped[meeting(row)].append(row)
        rosters = {frozenset(instructor_ids(group)) for group in grouped.values()}
        if len({row["CRN"] for row in rows}) != 1:
            issues["duplicate listing code"].append(code)
            continue
        try:
            patterns = {key: meeting_slot(key) for key in grouped}
        except ValueError as error:
            issues["invalid meeting"].append(f"{code}: {error}")
            patterns = {}
        primary = None
        if len(patterns) == 1:
            primary = next(iter(patterns))
        elif patterns:
            expected = pattern["minutes"]
            if section_block(code) and expected is not None:
                expected *= 2
            candidates = [key for key, slot in patterns.items() if slot and slot.weekly_minutes == expected]
            selection = overrides["meeting_primaries"].get(code)
            if selection:
                candidates = [key for key, slot in patterns.items() if slot and slot.name == selection]
            if len(candidates) == 1 and len(rosters) == 1 and all(patterns.values()):
                primary = candidates[0]
            else:
                issues["multiple meetings need review"].append(f"{code}: {list(patterns)}")

        extras = sorted(key for key in patterns if primary is not None and key != primary)
        for index, key in enumerate([primary, *extras]):
            current = code if index == 0 else f"{code}si{index if index > 1 else ''}"
            if index and current in sections:
                raise ValueError(f"SI suffix duplicates listing {current}")
            slot = patterns[key] if key is not None else None
            room = None
            requires_room = False
            if key and key[3] not in ("", "ONLINE", "VIRT"):
                unit = f"{key[3]} {key[4]}".strip()
                room = overrides["rooms"].get(unit, rooms.get(unit.upper()))
                requires_room = True
                if room not in rooms.values():
                    issues["missing curated room"].append(f"{unit}: {current}")
                    room = None
            elif key and key[4] and not key[3]:
                issues["missing building"].append(f"{key[4]}: {current}")
                requires_room = True
            eligible_slots: list[str] = []
            eligible_tags: list[str] = []
            if slot:
                slots[slot.name] = slot.record()
                current_rule = si_rule if index else pattern
                current_kind = "si" if index else kind
                current_hours = 1 if index else hours
                observations[current] = dict(section=current, course=course, room=room, slot=slot.name, band=slot.band,
                    classification=baseline.get("enrollment_classification"), credits=0 if index else historical_credits,
                    schedule_type=current_kind, contact_hours=current_hours, weekly_minutes=slot.weekly_minutes,
                    expected_minutes=(current_rule["minutes"] * (2 if section_block(code) else 1)
                                      if current_rule["minutes"] is not None else None))
                # A borrowed room was available only for the observed meeting.
                if room in borrowed_rooms or hurricane or section_block(code) or (delivery or baseline.get("delivery_method")) == "online":
                    eligible_slots = [slot.name]
                else:
                    eligible_slots, eligible_tags = eligibility(
                        current, slot, current_rule,
                        f"{current_kind}/{current_hours} hours room={key[3]} {key[4]} session={first['Session']}" if key else "",
                    )
                if not requires_room or room:
                    assignments[current] = dict(section=current, slot=slot.name, room=room)
            inputs[current] = dict(code=current, course=course, department=department,
                faculty=[] if index else sorted(names[emp] for emp in instructor_ids(rows) if emp in names),
                rooms=[room] if room else [], slots=eligible_slots, slot_tags=eligible_tags,
                credit_hours=0 if index else credits, workload_credits=0 if index else None if workload == baseline.get("workload_credits") else workload,
                contact_hours=1 if index else None if contact == fixed_hours else contact,
                schedule_type=None if index or kind == baseline.get("schedule_type") else kind or None,
                delivery_method=None if delivery == baseline.get("delivery_method") else delivery,
                seats_capacity=int(first["Seats CAP"]), waitlist_capacity=int(first["Waitlist Capacity"] or 0),
                campus=first["Campus"] or None, requires_room=requires_room,
                unscheduled=slot is None, supplemental_for=code if index else None)
            if index == 0 and slot and key and key[3] not in ("", "ONLINE", "VIRT") and key[4]:
                cross_candidates[slot.name, room or f"{key[3]} {key[4]}", section_block(code)].append(code)

    aliases: dict[str, str] = {}
    remaining_primaries = dict(overrides["cross_list_primaries"])
    for _, codes in sorted(cross_candidates.items()):
        if len(codes) < 2:
            continue
        # A reviewed group can use geometry alone. Shared Argos identifiers
        # distinguish automatic candidates from unrelated room overlaps.
        groups: list[tuple[list[str], str | None]] = []
        for key, primary in list(remaining_primaries.items()):
            members = key.split(",")
            if len(members) >= 2 and set(members) <= set(codes):
                groups.append((members, primary))
                del remaining_primaries[key]
                codes = [code for code in codes if code not in members]
        by_label: dict[str, list[str]] = defaultdict(list)
        for code in codes:
            label = sections[code][0]["Xlist"]
            if label:
                by_label[label].append(code)
        groups.extend((members, None) for members in by_label.values() if len(members) >= 2)
        for members, selected in groups:
            roster = {name for code in members for name in inputs[code]["faculty"]}
            primary = selected
            if not primary and len(roster) == 1:
                department = faculty[next(iter(roster))]["department"]
                options = [code for code in members if inputs[code]["department"] == department]
                if len(options) == 1:
                    primary = options[0]
            if primary not in members:
                if selected:
                    raise ValueError(f"cross-list primary {selected} is outside {members}")
                issues["cross-list primary needed"].append(", ".join(members))
                for code in members:
                    inputs[code]["unscheduled"] = True
                    assignments.pop(code, None)
                continue
            for code in members:
                if code == primary:
                    continue
                aliases[code] = primary
                inputs[code].update(primary_section=primary, rooms=[], slots=[], slot_tags=[],
                                    faculty=[], requires_room=False, unscheduled=True)
                assignments.pop(code, None)
    if remaining_primaries:
        raise ValueError(f"cross-list overrides do not share a room, time, and term block: {', '.join(remaining_primaries)}")

    co_instructors: dict[str, list[str]] = read_json("co-instructors.json")
    for code, rows in sections.items():
        if code not in inputs:
            continue
        additional = co_instructors.get(rows[0]["CRN"], [])
        if not additional:
            continue
        primary = inputs[aliases.get(code, code)]
        for name in additional:
            faculty.setdefault(name, dict(name=name, department=inputs[code]["department"]))
        primary["faculty"] = sorted(set(primary["faculty"]).union(additional))

    for record in inputs.values():
        parent = record["supplemental_for"]
        if parent in aliases:
            # A duplicated SI row for a secondary listing belongs to the
            # physical primary meeting. Suppress duplicates below.
            record["supplemental_for"] = aliases[parent]
    seen_si: set[tuple[str, tuple[str, ...], tuple[str, ...], tuple[str, ...]]] = set()
    for code, record in list(inputs.items()):
        if record["supplemental_for"] is None:
            continue
        assignment = assignments.get(code)
        key = (record["supplemental_for"], tuple(record["rooms"]), tuple(record["slots"]),
               (assignment["slot"],) if assignment else tuple(record["slot_tags"]))
        if key in seen_si:
            del inputs[code]
            assignments.pop(code, None)
        seen_si.add(key)

    # Keep the original curated definitions on disk, and defer only their
    # unavailable section selectors in this term's edit plan.
    for group in records["conflict_group"]:
        group["courses"] = [code for code in group["courses"] if code not in excluded or code in renumberings]
        missing = set(group["sections"]) - inputs.keys()
        if missing:
            issues["curriculum sections absent"].append(f"{group['name']}: {', '.join(sorted(missing))}")
            group["sections"] = [code for code in group["sections"] if code in inputs]
    anti_conflicts = []
    for rule in records["anti_conflict"]:
        rule["courses"] = [code for code in rule["courses"] if code not in excluded or code in renumberings]
        if rule["section"] not in inputs:
            issues["anti-conflict sections absent"].append(rule["section"])
            continue
        missing = set(rule["sections"]) - inputs.keys()
        if missing:
            issues["anti-conflict sections absent"].append(f"{rule['section']}: {', '.join(sorted(missing))}")
        rule["sections"] = [code for code in rule["sections"] if code in inputs]
        if rule["sections"] or rule["courses"]:
            anti_conflicts.append(rule)
    records["anti_conflict"] = anti_conflicts
    for preferences in records["preferences"]:
        available = []
        for request in preferences["requests"]:
            if request["section"] and request["section"] not in inputs:
                issues["preference sections absent"].append(f"{preferences['faculty']}: {request['section']}")
            else:
                available.append(request)
        preferences["requests"] = available

    for code in overrides["omit_placements"]:
        if code not in inputs:
            raise ValueError(f"placement omission names unknown section {code}")
        assignments.pop(code, None)

    disputed: set[str] = set()
    for first, second in combinations(assignments.values(), 2):
        a, b = inputs[first["section"]], inputs[second["section"]]
        a_block = section_block(a["supplemental_for"] or a["code"])
        b_block = section_block(b["supplemental_for"] or b["code"])
        if (a_block and b_block and a_block != b_block
                or not slot_named(first["slot"]).overlaps(slot_named(second["slot"]))):
            continue
        if (first["room"] and first["room"] == second["room"]
                or set(a["faculty"]) & set(b["faculty"])
                or a["supplemental_for"] == b["code"] or b["supplemental_for"] == a["code"]):
            issues["overlapping assignments"].append(f"{a['code']} / {b['code']}")
            disputed.update((a["code"], b["code"]))

    # Tag-expanded times are filtered by the server's faculty windows.
    # Assume core availability for active instructors and extend outside core
    # only to tagged patterns evidenced by one of their seed assignments.
    windows_by_faculty: dict[str, set[tuple[int, int, int]]] = {}
    for record in inputs.values():
        if record["unscheduled"]:
            continue
        for name in record["faculty"]:
            windows = windows_by_faculty.setdefault(name, {(15, 540, 990), (16, 540, 720)})
            for tag in record["slot_tags"]:
                for member in tags[tag]["slots"]:
                    slot = slot_named(member)
                    if slot.band != "core":
                        days = sum(1 << DAYS.index(day) for day in slot.days)
                        windows.add((days, slot.start, slot.start + slot.duration))
    records["availability"] = [
        dict(faculty=name, windows=[dict(days=days, start=start, end=end) for days, start, end in sorted(windows)],
             blocked_slots=[])
        for name, windows in sorted(windows_by_faculty.items())
    ]

    records.update(course=list(catalog.values()), faculty=list(faculty.values()), slot=list(slots.values()),
                   slot_tag=list(tags.values()), section=list(inputs.values()))
    patterns_report = [dict(observations[code], tags=record["slot_tags"])
                       for code, record in inputs.items() if not record["unscheduled"]]
    return dict(records=records, patterns=patterns_report, assignments=[value for code, value in assignments.items() if code not in disputed],
                issues={kind: sorted(set(details)) for kind, details in sorted(issues.items())})


if __name__ == "__main__":
    json.dump(plan(), sys.stdout, ensure_ascii=False, indent=2)
    print()
