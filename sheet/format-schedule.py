#!/usr/bin/env -S uv run -q --script
# /// script
# requires-python = ">=3.13"
# dependencies = [
#   "protobuf",
#   "xlsxwriter>=3.2.9,<4",
# ]
# ///

PREVIOUS_FILE = 'previous.csv'
NEW_XLSX = 'updated.xlsx'

# Room capacities for scheduled classes
CAPACITY_MAP = {
    'Smith 107': '32',
    'Smith 108': '32',
    'Smith 109': '32',
    'Smith 112': '24',
    'Smith 113': '24',
    'Smith 116': '38',
    'Smith 117': '38',
}

# Capacities for individual/independent study sections (default is 10)
INDIVIDUAL_CAPACITY_MAP = {
}

# LEC type overrides (default is LEC for lectures/online, INV for individual, LAB for labs)
# Keys can be course numbers (e.g., "4920R") or "SUBJECT COURSE" (e.g., "SET 1000")
LEC_TYPE_MAP = {
    '4920':     'INT',   # Internships
    '4920R':    'INT',   # Internships
    'SE 4930R': 'INT',   # Software Entrepreneurial Exploration is like an internship
    'SET 1000': 'LAB',   # Lab sections
}

# Default subject filter for the Computing workbook
VALID_SUBJECTS = {'CS', 'IT', 'SD', 'SE', 'SET', 'UXD'}

# Room prefixes to skip (not real classrooms)
SKIP_ROOM_PREFIXES = {'SUCCESS'}

# Room name transformations: prefix -> replacement
# If a room starts with the key, replace that prefix with the value
ROOM_TRANSFORMS = {
    'SET 105':  'SET 105',      # Normalize variations like "SET 105A"
    'Holland ': 'HCC ',         # "Holland 123" -> "HCC 123"
}

# Courses to skip in previous schedule (mark as SKIP instead of DELETE)
SKIP_COURSES = {
    ('IT', '4060'),
    ('IT', '4070'),
}

# Section suffixes that should be skipped
SKIP_SECTION_SUFFIXES = ('S', 'J', 'X')

# Last names that indicate placeholder faculty (case-insensitive)
# These faculty get blank name fields, but are noted in team-teach annotations
PLACEHOLDER_LAST_NAMES = {'hire', 'adjunct', 'faculty'}

FACULTY_IDS = {
    'Bart Stander':     '00003379',
    'Brayden Connole':  '00525693',
    'Carol Stander':    '00004136',
    'Curtis Larsen':    '00003064',
    'Philip Daley':     '00227773',
    'DJ Holt':          '00005694',
    'Eric Pedersen':    '00002139',
    'Jay Sneddon':      '00336758',
    'Jeff Compas':      '00509394',
    'Joe Francom':      '00003177',
    'Lora Klein':       '00264610',
    'Matt Kearl':       '00117731',
    'Phil Daley':       '00227773',
    'Ren Quinn':        '00171908',
    'Russ Ross':        '00051975',
    'Yuanfei Sun':      '00525373',
}

# columns
CRN=0
FID=1
LNAME=2
FNAME=3
SUBJECT=6
COURSE=7
SECTION=8
TITLE=9
CAMPUS=10
ACTIVE=11
LEC=12
DELIVERY=13
SESSION=14
CREDITS=15
WLF=16
BUD=17
DAYS=19
BEGTIME=20
ENDTIME=21
CAP=22
ENROLL=23
WAITCAP=24
WAITACT=25
BLDG=26
ROOM=27
XLIST=28

EXPECTED_COLUMNS = (
    'CRN',
    'Fac ID',
    'Lname',
    'Fname',
    'Minitial',
    'Position',
    'Subject',
    'Course',
    'Section',
    'Title',
    'Campus',
    'Active or Cncld',
    'LEC or Oth',
    'Crse Del Type',
    'Session',
    'Credits',
    'WLF',
    'Bud Code',
    'Contact Hrs',
    'Days',
    'Beg Time',
    'End Time',
    'Seats CAP',
    'Enroll',
    'Waitlist Capacity',
    'Waitlist Actual',
    'Bldg',
    'Rm',
    'Xlist',
)

import argparse
import csv
import sys
from collections import defaultdict
from dataclasses import dataclass
from enum import Enum
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "data"))
from argos import catalog_capture, course_number, excluded_section
from snapshot import DEFAULT_ENDPOINT, active_positions, meeting_pattern, read_snapshot

from xlsxwriter import Workbook
from xlsxwriter.format import Format
from xlsxwriter.worksheet import Worksheet

type BlockSessions = tuple[str, str]
@dataclass(frozen=True)
class Listing:
    title: str
    credits: float | None
    workload: float | None
    seats: int | None
    waitlist: int | None
    campus: str | None
    course_format: str | None


type RawSection = tuple[str | None, str, str | None, str | None, str, Listing, str | None]

YELLOW = '#FFFF50'
GREEN = '#63BB36'
RED = '#AB3012'
NUMERIC_COLUMNS = frozenset({CREDITS, WLF, CAP, ENROLL, WAITCAP, WAITACT})

class RowState(Enum):
    NORMAL = 'normal'
    INSERT = 'insert'
    DELETE = 'delete'
    SKIP = 'skip'

@dataclass(frozen=True)
class OutputRow:
    values: list[str]
    state: RowState = RowState.NORMAL
    changed_columns: frozenset[int] = frozenset()

def validate_headings(actual: list[str]) -> None:
    mismatches = []
    column_count = max(len(actual), len(EXPECTED_COLUMNS))
    for index in range(column_count):
        expected = EXPECTED_COLUMNS[index] if index < len(EXPECTED_COLUMNS) else None
        found = actual[index] if index < len(actual) else None
        if expected != found:
            mismatches.append(
                f'column {index + 1}: expected {expected!r}, found {found!r}')

    if mismatches:
        details = '\n'.join(f'  {mismatch}' for mismatch in mismatches)
        raise ValueError(f'previous schedule headings do not match:\n{details}')

def get_old(filename: str) -> list[list[str]]:
    with open(filename, newline='') as fp:
        reader = csv.reader(fp)
        headings = next(reader, None)
        if headings is None:
            print('Error: previous schedule is empty', file=sys.stderr)
            sys.exit(1)
        try:
            # The full Argos report appends employee email and the public message.
            if headings[XLIST + 1:] == ["UT Email", "Message"]:
                headings = headings[:XLIST + 1]
            validate_headings(headings)
        except ValueError as error:
            print(f'Error: {error}', file=sys.stderr)
            sys.exit(1)
        result = [headings, *(row[:XLIST+1] for row in reader)]
    print(f'read previous schedule with {len(result)} rows')
    return result

def is_placeholder_faculty(name):
    """Check if faculty name is a placeholder based on last name."""
    if name is None:
        return False
    parts = name.replace('.', ' ').split()
    if parts:
        last = parts[-1].lower()
        if last in PLACEHOLDER_LAST_NAMES:
            return True
    return False

def get_block_sessions(term: str) -> BlockSessions:
    semester = term.partition(' ')[0].casefold()
    if semester == 'spring':
        return ('2', '3')
    if semester == 'fall':
        return ('6', '7')
    raise ValueError(f'unsupported semester in database term {term!r}')

def get_new(endpoint: str, expected_root: str | None, all_departments: bool = False) -> tuple[str, list[RawSection], BlockSessions, str]:
    root, inputs, prepared = read_snapshot(endpoint, expected_root)
    positions = active_positions(inputs, prepared)
    slots = {slot.name: meeting_pattern(slot) for slot in inputs["slot"]}
    if not inputs["term"]:
        raise ValueError("server has no term")
    block_sessions = get_block_sessions(inputs["term"][0].name)
    courses = {course.code: course for course in inputs["course"]}
    listings = {}
    faculty_ids = {
        faculty.name: faculty.employee_number for faculty in inputs["faculty"] if faculty.HasField("employee_number")
    }
    records = {s.code: s for s in inputs["section"]}
    cross_listed = {m.code for m in inputs["meeting"] if m.cross_listed}
    formats = {"lecture": "LEC", "lab_with_credit": "LBC", "lab_no_credit": "LAB",
               "individualized_instruction": "INV", "combined_lecture_lab": "LEL",
               "internship": "INT", "practicum": "PRA", "small_group": "SGP", "studio": "STU"}
    for section in records.values():
        course = courses[section.course]
        credits = None
        if course.HasField("minimum_credits") and course.HasField("maximum_credits") and course.minimum_credits == course.maximum_credits:
            credits = course.minimum_credits
        workload = course.workload_credits if course.HasField("workload_credits") else None
        listings[section.code] = Listing(
            course.title,
            section.credit_hours if section.HasField("credit_hours") else credits,
            section.workload_credits if section.HasField("workload_credits") else workload,
            section.seats_capacity if section.HasField("seats_capacity") else None,
            section.waitlist_capacity if section.HasField("waitlist_capacity") else None,
            section.campus if section.HasField("campus") else None,
            formats.get(section.schedule_type or course.schedule_type),
        )

    # One export row per registration and physical meeting, including shared meetings.
    activities = {activity.code: activity for activity in prepared["prepared_meeting"]}
    paired: dict[str, str] = {}
    for activity in activities.values():
        if activity.contained_by:
            paired[activity.code] = activity.contained_by
            paired[activity.contained_by] = activity.code
    rows = [(code, activity.code, activity.listings) for activity in activities.values() for code in activity.listings]
    rows.extend((code, None, [code]) for code in listings if records[code].unscheduled)
    lst: list[RawSection] = []
    for section, activity_key, participants in rows:
        if not all_departments and section.partition(" ")[0] not in VALID_SUBJECTS:
            continue
        record = records[section]
        slot, room = positions.get(activity_key, (None, None))
        time_slot = slots[slot] if slot is not None else None
        # Skip non-classroom rooms
        if room is not None and any(room.startswith(prefix) for prefix in SKIP_ROOM_PREFIXES):
            continue
        # Apply room name transformations
        if room is not None:
            for prefix, replacement in ROOM_TRANSFORMS.items():
                if room.startswith(prefix):
                    room = replacement + room[len(prefix):]
                    break

        # Parse instructors (placeholder faculty handled later by is_placeholder_faculty)
        instructors = list(record.faculty) or [None]

        # Separate real faculty from placeholders
        real_faculty = [f for f in instructors if f and not is_placeholder_faculty(f)]
        placeholder_faculty = [f for f in instructors if f and is_placeholder_faculty(f)]

        # Determine primary instructor and team teach annotation
        if real_faculty:
            primary = real_faculty[0]
            # Other real faculty + all placeholders go in xlist annotation
            others = real_faculty[1:] + placeholder_faculty
        elif placeholder_faculty:
            # No real faculty, use first placeholder
            primary = placeholder_faculty[0]
            others = placeholder_faculty[1:]
        else:
            primary = None
            others = []

        # Build xlist annotation for team teaching
        xlist = ''
        for other in others:
            if other:
                # Format name: "First Last" from "First.Last" or "First Last"
                if '.' in other:
                    parts = other.split('.')
                else:
                    parts = other.split()
                name = ' '.join(parts)
                if xlist:
                    xlist += '; '
                xlist += f'team teach w/{name}'

        faculty_id = faculty_ids.get(primary) if primary else None
        annotations = [xlist] if xlist else []
        for other in participants:
            if other != section:
                label = "xlist with" if activity_key in cross_listed else "meets with"
                annotations.append(f"{label} {other}")
        if activity_key and activity_key in paired:
            for peer in activities[paired[activity_key]].listings:
                annotations.append(f"same start and room as {peer} on shared days")
        if activity_key and slot is None:
            annotations.append("UNPLACED")
        lst.append((primary, section, room, time_slot, "; ".join(annotations), listings[section], faculty_id))
    print(f'read active placement with {len(lst)} listing rows')
    return root, lst, block_sessions, inputs["term"][0].name

def split_fields(row: RawSection, block_sessions: BlockSessions) -> list[str] | None:
    (raw_instructor, raw_course, raw_room, raw_time, xlist_annotation, listing,
     faculty_id) = row

    if raw_time is not None and raw_room is None:
        raw_room = ""

    out = [''] * (XLIST+1)
    out[XLIST] = xlist_annotation  # Set team teach annotation

    if raw_instructor is None:
        (fname, lname) = ('', '')
    elif '.' in raw_instructor:
        (fname, lname) = raw_instructor.split('.', 1)
    elif ' ' in raw_instructor:
        (fname, lname) = raw_instructor.split(maxsplit=1)
    else:
        (fname, lname) = (raw_instructor, '')
    if fname == 'adjunct':
        (fname, lname) = (lname, '')
    if fname == 'unknown':
        (fname, lname) = ('', '')
    # Skip placeholder faculty in the output (leave name fields blank)
    if is_placeholder_faculty(raw_instructor):
        (fname, lname) = ('', '')
    out[FID] = faculty_id or FACULTY_IDS.get(f'{fname} {lname}', '')
    (out[FNAME], out[LNAME]) = (fname, lname)
    # Store course title from database for use in merge
    out.append(listing.title)  # Temporary field at end, will be removed in merge

    space = raw_course.index(' ')
    hyphen = raw_course.index('-')
    subject = raw_course[:space]
    course = raw_course[space+1:hyphen]
    section_n = raw_course[hyphen+1:]
    out[SUBJECT] = subject
    out[COURSE] = course
    out[SECTION] = section_n
    credits = '' if listing.credits is None else f'{listing.credits:g}'

    if raw_room is not None and raw_time is None:
        print(f'section {raw_course} has room {raw_room} but no time')
        sys.exit(1)
    elif raw_room is None and raw_time is not None:
        print(f'section {raw_course} has time slot {raw_time} but no room')
        sys.exit(1)
    elif raw_time is None and "UNPLACED " in xlist_annotation:
        out[CAMPUS] = listing.campus or ""
    elif raw_room is None and raw_time is None:
        # online/individual
        if section_n.startswith('4'):
            # online
            out[CAP] = '40'
            out[BLDG] = 'ONLINE'
            out[CAMPUS] = 'O01'
            out[LEC] = 'LEC'
            out[DELIVERY] = 'I'
        else:
            # individual
            out[CAP] = get_capacity_individual(raw_course)
            out[CAMPUS] = 'A01'
            out[LEC] = 'INV'
            out[DELIVERY] = 'P'
    else:
        # lecture class
        if raw_room is None:
            raise RuntimeError(f'section {raw_course} unexpectedly has no room')
        if raw_room != '':
            (building, room) = raw_room.split()
            out[BLDG] = building.upper()
            out[ROOM] = room
            if raw_room in CAPACITY_MAP:
                out[CAP] = CAPACITY_MAP[raw_room]
            elif listing.seats is None:
                print('unknown room capacity:', row)
                sys.exit(1)
        (out[DAYS], out[BEGTIME], out[ENDTIME]) = split_time(raw_time)
        out[CAMPUS] = 'A01'
        out[LEC] = 'LEC'
        out[DELIVERY] = 'P'

    # Apply LEC type overrides (check course number, then "SUBJECT COURSE")
    if course in LEC_TYPE_MAP:
        out[LEC] = LEC_TYPE_MAP[course]
    elif f'{subject} {course}' in LEC_TYPE_MAP:
        out[LEC] = LEC_TYPE_MAP[f'{subject} {course}']

    # Apply stored listing values after the legacy presentation defaults.
    # A missing workload stays blank until an actual workload is recorded.
    if listing.course_format is not None:
        out[LEC] = listing.course_format
    if listing.campus is not None:
        out[CAMPUS] = listing.campus
    if listing.seats is not None:
        out[CAP] = str(listing.seats)
    out[WLF] = '' if listing.workload is None else f'{listing.workload:g}'

    if section_n.endswith('A'):
        out[SESSION] = block_sessions[0]
    elif section_n.endswith('B'):
        out[SESSION] = block_sessions[1]
    else:
        out[SESSION] = '1'

    out[ACTIVE] = 'A'
    out[CREDITS] = credits
    out[BUD] = 'BA'
    out[ENROLL] = '0'
    out[WAITCAP] = '10' if listing.waitlist is None else str(listing.waitlist)
    out[WAITACT] = '0'

    return out

def merge(past: list[list[str]], future: list[list[str]], renumberings: dict[str, str]) -> list[OutputRow]:
    # Match registrations first. Reordering or adding meetings must never
    # consume another section's CRN within the course.
    type Key = tuple[str, str, str]
    def key(row: list[str]) -> Key:
        number = row[SECTION].upper()
        return row[SUBJECT], row[COURSE], number.zfill(2) if number.isdigit() else number

    old: dict[Key, list[list[str]]] = defaultdict(list)
    new: dict[Key, list[list[str]]] = defaultdict(list)
    for row in past[1:]:
        subject, course, number = key(row)
        old[subject, course_number(subject, course, renumberings), number].append(row)
    for row in future:
        new[key(row)].append(row)
    out = [OutputRow(past[0])]
    # Preserve the single unambiguous section renumbering within a course.
    for course in {k[:2] for k in new}:
        remaining = [k for k in old.keys() - new.keys() if k[:2] == course and not skip_row(*k)]
        additions = [k for k in new.keys() - old.keys() if k[:2] == course]
        if len(remaining) == len(additions) == 1 and len({row[CRN] for row in old[remaining[0]]}) == 1:
            old[additions[0]] = old.pop(remaining[0])

    for registration in sorted(old.keys() | new.keys()):
        previous = old.get(registration, [])
        proposed = new.get(registration, [])
        crns = {r[CRN] for r in previous if r[CRN]}
        if proposed and len(crns) > 1:
            raise ValueError(f"Multiple prior CRNs for {registration}")
        crn = next(iter(crns), "")
        for row in proposed:
            row[TITLE] = row.pop()
            row[CRN] = crn
        # Consume exact patterns before comparing any changed rows.
        for row in sorted(proposed, key=lambda r: not any(r[DAYS:ENDTIME+1] == p[DAYS:ENDTIME+1] for p in previous)):
            if not previous:
                out.append(OutputRow(row, RowState.INSERT))
                continue
            i = min(range(len(previous)), key=lambda j: (
                previous[j][DAYS:ENDTIME+1] != row[DAYS:ENDTIME+1], previous[j][BLDG:ROOM+1] != row[BLDG:ROOM+1]))
            prior = previous.pop(i)
            row[TITLE] = prior[TITLE] or row[TITLE]
            out.append(OutputRow(row, changed_columns=diff(prior, row)))
        for prior in previous:
            out.append(OutputRow(prior, RowState.SKIP if not prior[CRN] or skip_row(*registration) else RowState.DELETE))
    return out

def skip_row(subject, course, section):
    if (subject, course) in SKIP_COURSES:
        return True
    if section.endswith(SKIP_SECTION_SUFFIXES):
        return True
    return False

def get_capacity_individual(course):
    return INDIVIDUAL_CAPACITY_MAP.get(course, '10')

def split_time(time_slot):
    days = ''
    plus = time_slot.index('+')
    for (index, ch) in enumerate(time_slot):
        if ch.isdigit():
            (days, start) = (time_slot[:index], time_slot[index:plus])
            break
    minutes = int(time_slot[plus+1:], 10)
    start_hour = int(start[:2], 10)
    start_minute = int(start[2:], 10)
    end = start_minute + minutes
    end_hour = start_hour + end//60
    end_minute = end%60
    end = f'{end_hour:02d}{end_minute:02d}'
    return (days, start, end)
    

def diff(left: list[str], right: list[str]) -> frozenset[int]:
    changed_columns = set()
    for i in range(4, len(left)):
        (a, b) = (str(left[i]), str(right[i]))
        l = max(len(a), len(b))
        (a, b) = (a.rjust(l, '0'), b.rjust(l, '0'))
        if a != b:
            changed_columns.add(i)
    return frozenset(changed_columns)

def cell_format(row: OutputRow, column: int, formats: dict[str, Format]) -> Format | None:
    if row.state == RowState.INSERT:
        return formats['insert']
    if row.state == RowState.DELETE:
        return formats['delete']
    if column in row.changed_columns:
        return formats['changed']
    return None

def write_cell(
    sheet: Worksheet,
    row: int,
    column: int,
    value: str,
    output_format: Format | None,
) -> None:
    if row > 0 and column in NUMERIC_COLUMNS and value != '':
        sheet.write_number(row, column, float(value), output_format)
    else:
        sheet.write(row, column, value, output_format)

def write_xlsx(filename: str, rows: list[OutputRow], root: str) -> None:
    with Workbook(filename) as workbook:
        workbook.set_custom_property("Marmot snapshot root", root)
        sheet = workbook.add_worksheet('Schedule')
        formats = {
            'changed': workbook.add_format({'bg_color': YELLOW}),
            'insert': workbook.add_format({'bg_color': GREEN}),
            'delete': workbook.add_format({'bg_color': RED}),
        }

        for row_index, row in enumerate(rows):
            for column, value in enumerate(row.values):
                write_cell(sheet, row_index, column, value,
                           cell_format(row, column, formats))

        for column in range(XLIST + 1):
            width = max(len(row.values[column]) for row in rows) + 2
            sheet.set_column(column, column, min(width, 50))

def main() -> None:
    parser = argparse.ArgumentParser(description="Compare the active schedule with a prior CSV.")
    parser.add_argument("--endpoint", default=DEFAULT_ENDPOINT)
    parser.add_argument("--all-departments", action="store_true", help="Include all scheduling departments")
    parser.add_argument("--root", help="require this verified snapshot root")
    parser.add_argument("--previous", default=PREVIOUS_FILE)
    parser.add_argument("--output", default=NEW_XLSX)
    args = parser.parse_args()
    old = get_old(args.previous)
    root, raw_sections, block_sessions, term = get_new(args.endpoint, args.root, args.all_departments)
    new = [split_fields(row, block_sessions) for row in raw_sections]
    new = [row for row in new if row is not None]
    subjects = {row[SUBJECT] for row in new} if args.all_departments else VALID_SUBJECTS
    old = [old[0], *(row for row in old[1:] if row[SUBJECT] in subjects)]
    new.sort(key=lambda row: (row[SUBJECT], row[COURSE], row[SECTION], row[DAYS] if len(row[DAYS]) > 1 else '~'+row[DAYS], row[BEGTIME]))
    renumberings = {}
    if term == "Fall 2027":
        _, _, renumberings = catalog_capture()
        old = [old[0], *(row for row in old[1:] if row[ACTIVE] == "A" and not excluded_section(row[SECTION]))]
    out = merge(old, new, renumberings)
    write_xlsx(args.output, out, root)

if __name__ == '__main__':
    try:
        main()
    except (OSError, ValueError) as error:
        raise SystemExit(f'format-schedule: {error}') from None
