#!/usr/bin/env python3

import csv
import json
import re
import subprocess
import sys
from collections import Counter, defaultdict
from dataclasses import dataclass
from itertools import combinations
from pathlib import Path
from typing import Any, TypedDict

from argos import catalog_capture, course_number, excluded_section
from bell import Pattern, band_for, pattern_for, read_bell

DATA = Path(__file__).resolve().parent
DAYS = "MTWRFSU"
WORKLOAD_MINIMUM: dict[str, int | None] = {
    "ASTPRO": 12, "ASPROF": 12, "PROF": 12,
    "INST": 15, "VSPROF": 15,
    "ADJINS": None, "ADJASO": None, "ADPROF": None,
}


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
        return band_for(self.days, self.start, self.duration)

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
    extractor, captured, renumberings = catalog_capture()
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
            row["Course"] = course_number(row["Subject"], row["Course"], renumberings)
            if f"{row['Subject']} {row['Course']}" in excluded:
                issues["excluded course sections"].append(section_code(row))
                continue
            if excluded_section(row["Section"]):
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
        first, middle, last = Counter((row["Fname"], row["Minitial"], row["Lname"]) for row in rows).most_common(1)[0][0]
        positions = {row["Position"] for row in rows if row["Position"]}
        position = next(iter(positions)) if len(positions) == 1 else None
        if not position or position not in WORKLOAD_MINIMUM:
            issues["faculty position"].append(f"{name}: {sorted(positions)}")
        faculty[name] = dict(faculty.get(name, {}), name=name, department=department, employee_number=employee,
                             first_name=first or None, middle_initial=middle or None, last_name=last or None,
                             position=position, minimum_workload_credits=WORKLOAD_MINIMUM.get(position or ""))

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
        supplemental = any("Supplemental Instruction" in row["Message"] for row in rows)
        if code in overrides["si_without_message"]:
            issues["SI without source message"].append(code)
            supplemental = True
        multiple = len(patterns) > 1 and not supplemental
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
            if len(candidates) == 1 and len(rosters) == 1 and all(patterns.values()) and (supplemental or selection):
                primary = candidates[0]
                if multiple:
                    total = sum(slot.weekly_minutes for slot in patterns.values() if slot)
                    if expected is not None and total != expected:
                        issues["weekly minute mismatch"].append(f"{code} combined {total} min (expected {expected})")
            else:
                issues["multiple meetings need review"].append(f"{code}: {list(patterns)}")

        extras = sorted(key for key in patterns if primary is not None and key != primary)
        for index, key in enumerate([primary, *extras]):
            si = supplemental and index > 0
            current = code if index == 0 else f"{code}.{index + 1}"
            if index and current in sections:
                raise ValueError(f"meeting suffix duplicates listing {current}")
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
                current_rule = si_rule if si else pattern
                current_kind = "si" if si else kind
                current_hours = 1 if si else hours
                observations[current] = dict(section=current, crn=first["CRN"], listing=code, course=course, room=room, slot=slot.name, band=slot.band,
                    classification=baseline.get("enrollment_classification"), credits=0 if si else historical_credits,
                    schedule_type=current_kind, contact_hours=current_hours, weekly_minutes=slot.weekly_minutes,
                    expected_minutes=(current_rule["minutes"] * (2 if section_block(code) else 1)
                                      if not multiple and current_rule["minutes"] is not None else None))
                # A borrowed room was available only for the observed meeting.
                if multiple or room in borrowed_rooms or hurricane or section_block(code) or (delivery or baseline.get("delivery_method")) == "online":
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
                requires_room=requires_room, unscheduled=slot is None, meeting_of=code if index else None)
            if si:
                inputs[current].update(attending_faculty={"names": []}, counts_toward_contact=False,
                                       participates_in_curriculum=True, contact_hours=1, schedule_type="si")
            elif not index:
                inputs[current].update(credit_hours=credits,
                    workload_credits=None if workload == baseline.get("workload_credits") else workload,
                    contact_hours=None if contact == fixed_hours else contact,
                    schedule_type=None if kind == baseline.get("schedule_type") else kind or None,
                    delivery_method=None if delivery == baseline.get("delivery_method") else delivery,
                    enrollment_term="Fall 2026" if first["Enroll"] else None,
                    historical_enrollment=int(first["Enroll"]) if first["Enroll"] else None,
                    seats_capacity=int(first["Seats CAP"]), waitlist_capacity=int(first["Waitlist Capacity"] or 0),
                    campus=first["Campus"] or None)
            if len(patterns) == 1 and slot and key and key[3] not in ("", "ONLINE", "VIRT") and key[4]:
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
                inputs[code].update(rooms=[], slots=[], slot_tags=[],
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

    def listing_for(code: str) -> str:
        return inputs[code]["meeting_of"] or code

    def attendees(code: str) -> set[str]:
        roster = inputs[code].get("attending_faculty")
        return set(roster["names"] if roster is not None else inputs[listing_for(code)]["faculty"])

    participants: dict[str, set[str]] = {code: {listing_for(code)} for code in inputs}
    for code, attending in overrides["meeting_attendance"].items():
        inputs[code]["attending_faculty"] = dict(names=attending)
    for code, owner in overrides["shared_meetings"].items():
        if (code not in assignments or owner not in assignments or owner in overrides["shared_meetings"]
                or assignments[code]["slot"] != assignments[owner]["slot"]
                or assignments[code]["room"] != assignments[owner]["room"]
                or listing_for(code) in participants[owner]):
            raise ValueError(f"invalid shared meeting {code} with {owner}")
        if "attending_faculty" not in inputs[owner] and attendees(code) != attendees(owner):
            raise ValueError(f"shared meeting {owner} needs explicit attendance")
        inputs[code].update(shared_from=owner, rooms=[], slots=[], slot_tags=[], requires_room=False, attending_faculty=None)
        participants[owner].add(listing_for(code))
        del assignments[code]
    for code, exceptions in overrides["faculty_overlaps"].items():
        inputs[code]["overlaps"] = exceptions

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
            if not all(rule.get(field) for field in ("department", "program", "name")):
                raise ValueError(f"Review program and name for anti-conflict {rule['section']}")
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
        a_block = section_block(a["meeting_of"] or a["code"])
        b_block = section_block(b["meeting_of"] or b["code"])
        if (a_block and b_block and a_block != b_block
                or not slot_named(first["slot"]).overlaps(slot_named(second["slot"]))):
            continue
        shared = attendees(a["code"]) & attendees(b["code"])
        for src, other in ((a, b), (b, a)):
            shared.difference_update(e["faculty"] for e in src.get("overlaps", []) if e["other"] == other["code"])
        if (first["room"] and first["room"] == second["room"]
                or shared or participants[a["code"]] & participants[b["code"]]):
            issues["overlapping assignments"].append(f"{a['code']} / {b['code']}")
            disputed.update((a["code"], b["code"]))

    # Tag-expanded times are filtered by the server's faculty windows.
    # Assume core availability for active instructors and extend outside core
    # only to tagged patterns evidenced by one of their seed assignments.
    windows_by_faculty: dict[str, set[tuple[int, int, int]]] = {}
    for record in inputs.values():
        if record["unscheduled"] or record.get("shared_from"):
            continue
        for name in attendees(record["code"]):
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

    # Argos identifies the first component by the listing code. Give every
    # physical pattern and local participation an explicit numbered identity.
    def numbered(code: str) -> str:
        return code if inputs[code]["meeting_of"] else f"{code}.1"

    listings: list[dict[str, Any]] = []
    meetings: list[dict[str, Any]] = []
    memberships: list[dict[str, Any]] = []
    patterns_report: list[dict[str, Any]] = []
    for alias, primary in aliases.items():
        inputs[alias].update(faculty=list(inputs[primary]["faculty"]), workload_credits=0, unscheduled=False)
    for code, row in inputs.items():
        if not row["meeting_of"]:
            listings.append({key: row[key] for key in (
                "code", "course", "faculty", "unscheduled", "credit_hours",
                "workload_credits", "enrollment_term", "historical_enrollment", "seats_capacity", "waitlist_capacity", "campus", "contact_hours",
                "schedule_type", "delivery_method", "enrollment_classification") if key in row})
        if row["unscheduled"]:
            continue
        if code in aliases:
            memberships.append(dict(code=numbered(code), meeting=numbered(aliases[code]), reason="Cross-listing"))
            continue
        owner = row.get("shared_from", code)
        link: dict[str, Any] = dict(code=numbered(code), meeting=numbered(owner))
        if row.get("schedule_type") == "si":
            link.update(attending_faculty=dict(names=[]), counts_toward_contact=False, reason="Supplemental instruction")
        elif len(participants[owner]) > 1:
            # Retain each instructor's teaching assignment. The approved
            # physical roster determines who actually attends the shared time.
            approved = attendees(owner)
            contribution = approved.intersection(inputs[listing_for(code)]["faculty"])
            link.update(attending_faculty=dict(names=sorted(contribution)), reason="Fall 2027 shared meeting review")
        elif "attending_faculty" in row:
            link.update(attending_faculty=row["attending_faculty"], reason="Fall 2027 attendance review")
        memberships.append(link)
        if owner != code:
            continue
        physical = {key: row[key] for key in ("rooms", "slots", "slot_tags", "requires_room")}
        physical["code"] = numbered(code)
        physical["cross_listed"] = code in aliases.values()
        if len({inputs[listing]["department"] for listing in participants[code]}) > 1:
            physical["manager"] = inputs[listing_for(code)]["department"]
        if row["meeting_of"]:
            physical.update(contact_hours=row.get("contact_hours"), schedule_type=row.get("schedule_type"))
        if len(participants[owner]) > 1:
            assigned = {name for listing in participants[owner] for name in inputs[listing]["faculty"]}
            physical["additional_faculty"] = sorted(attendees(owner) - assigned)
            if physical["additional_faculty"]:
                physical["reason"] = "Fall 2027 shared meeting review"
        if row.get("overlaps"):
            physical["overlaps"] = [dict(e, other=numbered(e["other"])) for e in row["overlaps"]]
            physical["effects"] = [dict(faculty=name, skip_windows=False, skip_occupancy=False, skip_preferences=True)
                                   for name in sorted({e["faculty"] for e in row["overlaps"]})]
        meetings.append(physical)
        patterns_report.append(dict(observations[code], section=numbered(code), tags=row["slot_tags"]))

    options = {meeting["code"]: meeting for meeting in meetings}
    for member in memberships:
        if member["code"] == member["meeting"]:
            continue
        source = options[member["meeting"]]
        local = {key: source[key] for key in ("rooms", "slots", "slot_tags", "room_tags", "requires_room", "contact_hours", "schedule_type") if key in source}
        meetings.append(dict(local, code=member["code"]))

    records.update(course=list(catalog.values()), faculty=list(faculty.values()), slot=list(slots.values()),
                   slot_tag=list(tags.values()), section=listings, meeting=meetings, section_meeting=memberships)
    return dict(records=records, patterns=patterns_report,
                assignments=[dict(value, section=numbered(code)) for code, value in assignments.items() if code not in disputed],
                issues={kind: sorted(set(details)) for kind, details in sorted(issues.items())})


if __name__ == "__main__":
    json.dump(plan(), sys.stdout, ensure_ascii=False, indent=2)
    print()
