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

# Valid subject prefixes (others will cause an error)
VALID_SUBJECTS = {'CS', 'IT', 'SD', 'SE', 'SET', 'UXD', 'ZZ'}

# Section prefixes to skip entirely (not our department)
SKIP_SECTION_PREFIXES = {'MATH'}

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
from dataclasses import dataclass
from enum import Enum
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "data"))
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
            validate_headings(headings)
        except ValueError as error:
            print(f'Error: {error}', file=sys.stderr)
            sys.exit(1)
        result = [headings, *reader]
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

def get_new(endpoint: str, expected_root: str | None) -> tuple[str, list[RawSection], BlockSessions]:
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
    cross_listings: dict[str, list[str]] = {}
    for section in inputs["section"]:
        if section.primary_section:
            cross_listings.setdefault(section.primary_section, []).append(section.code)
        course = courses.get(section.course)
        if course:
            listings[section.code] = Listing(
                course.title,
                section.credit_hours if section.HasField("credit_hours") else None,
                section.workload_credits if section.HasField("workload_credits") else None,
                section.seats_capacity if section.HasField("seats_capacity") else None,
                section.waitlist_capacity if section.HasField("waitlist_capacity") else None,
                section.campus if section.HasField("campus") else None,
                course.format if course.HasField("format") else None,
            )

    # Include assigned faculty without a placement, as the original export
    # did. Cross-listed aliases are emitted by the existing formatter.
    lst: list[RawSection] = []
    for record in sorted(inputs["section"], key=lambda section: section.code):
        section = record.code
        if record.primary_section or (section not in positions and not record.faculty):
            continue
        slot, room = positions.get(section, (None, None))
        time_slot = slots.get(slot) if slot is not None else None
        # Skip sections from other departments
        if any(section.startswith(prefix) for prefix in SKIP_SECTION_PREFIXES):
            continue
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
        secondary_sections = cross_listings.get(section, [])
        primary_annotations = [xlist] if xlist else []
        primary_annotations.extend(f'xlist with {secondary}' for secondary in secondary_sections)
        lst.append((primary, section, room, time_slot, '; '.join(primary_annotations), listings[section], faculty_id))

        for secondary in secondary_sections:
            annotations = [annotation for annotation in (xlist, f'xlist with {section}')
                           if annotation]
            lst.append((primary, secondary, room, time_slot, '; '.join(annotations),
                        listings[secondary], faculty_id))
    print(f'read active placement with {len(lst)} placements')
    return root, lst, block_sessions

def split_fields(row: RawSection, block_sessions: BlockSessions) -> list[str] | None:
    (raw_instructor, raw_course, raw_room, raw_time, xlist_annotation, listing,
     faculty_id) = row

    # skip sections that are included just to force conflicts
    # but are not actually ours
    if raw_time is not None and raw_room is None:
        # PATCH
        if raw_course == 'SE 4990-01':
            raw_room = ''
        else:
            return None

    out = [''] * (XLIST+1)
    out[XLIST] = xlist_annotation  # Set team teach annotation

    if raw_instructor is None:
        (fname, lname) = ('', '')
    elif '.' in raw_instructor:
        (fname, lname) = raw_instructor.split('.')
    elif ' ' in raw_instructor:
        (fname, lname) = raw_instructor.split()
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
    if subject not in VALID_SUBJECTS:
        print(repr(row))
        print('unknown course prefix:', row)
        sys.exit(1)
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

def merge(past: list[list[str]], future: list[list[str]]) -> list[OutputRow]:
    out = [OutputRow(past[0])]
    past = past[1:]
    end_marker = future[-1][:]
    end_marker[COURSE] = '9999'
    past.append(end_marker)

    # Extract the temporary course_title field from future rows
    # It's appended after XLIST during split_fields
    db_titles = {}
    for frow in future:
        if len(frow) > XLIST + 1:
            course_key = (frow[SUBJECT], frow[COURSE])
            db_titles[course_key] = frow.pop()  # Remove and save

    for (i, frow) in enumerate(future):
        this_course = (frow[SUBJECT], frow[COURSE])
        next_section = None
        if i+1 < len(future) and (future[i+1][SUBJECT], future[i+1][COURSE]) == this_course:
            next_section = future[i+1][SECTION]
        prow = past[0]

        # skip over leftovers from previous course
        while (prow[SUBJECT], prow[COURSE]) < this_course:
            if prow[CRN] == '' or skip_row(prow[SUBJECT], prow[COURSE], prow[SECTION]):
                out.append(OutputRow(prow, RowState.SKIP))
            else:
                out.append(OutputRow(prow, RowState.DELETE))
            past = past[1:]
            prow = past[0]

        # any sections to be deleted, e.g., an old 03 before 40
        while (prow[SUBJECT], prow[COURSE]) == this_course and prow[SECTION][0] < frow[SECTION][0]:
            out.append(OutputRow(prow, RowState.DELETE))
            past = past[1:]
            prow = past[0]

        # Look for best matching section in same course
        # First try exact match, then try any unmatched section
        matched = False
        if (prow[SUBJECT], prow[COURSE]) == this_course:
            if sections_match(prow[SECTION], frow[SECTION]):
                # exact match
                frow[CRN] = prow[CRN]
                frow[TITLE] = prow[TITLE] if prow[TITLE] else db_titles.get(this_course, '')
                out.append(OutputRow(frow, changed_columns=diff(prow, frow)))
                past = past[1:]
                matched = True
            else:
                # Look ahead for unmatched old sections of the same course
                # that could be matched to this new section
                # Count how many new sections we have left for this course
                new_sections_remaining = 1
                for j in range(i+1, len(future)):
                    if (future[j][SUBJECT], future[j][COURSE]) == this_course:
                        new_sections_remaining += 1
                    else:
                        break

                # Count old sections for this course
                old_sections = []
                for j, p in enumerate(past):
                    if (p[SUBJECT], p[COURSE]) == this_course:
                        old_sections.append((j, p))
                    elif (p[SUBJECT], p[COURSE]) > this_course:
                        break

                # If there's exactly one old section and one new section for this course,
                # treat them as a match with modified section number
                if len(old_sections) == 1 and new_sections_remaining == 1:
                    _, match_prow = old_sections[0]
                    frow[CRN] = match_prow[CRN]
                    frow[TITLE] = match_prow[TITLE] if match_prow[TITLE] else db_titles.get(this_course, '')
                    out.append(OutputRow(frow, changed_columns=diff(match_prow, frow)))
                    past = past[1:]
                    matched = True

        if not matched:
            # Fill in title from database if missing
            if not frow[TITLE]:
                frow[TITLE] = db_titles.get(this_course, '')
            out.append(OutputRow(frow, RowState.INSERT))

    return out[:-1]

def sections_match(a, b):
    (a, b) = (str(a).upper(), str(b).upper())
    return a == b or '0'+a == b or a == '0'+b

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
    parser.add_argument("--root", help="require this verified snapshot root")
    parser.add_argument("--previous", default=PREVIOUS_FILE)
    parser.add_argument("--output", default=NEW_XLSX)
    args = parser.parse_args()
    old = get_old(args.previous)
    root, raw_sections, block_sessions = get_new(args.endpoint, args.root)
    new = [split_fields(row, block_sessions) for row in raw_sections]
    new = [row for row in new if row is not None]
    end_marker = split_fields(
        (None, 'ZZ 1111-11', 'Smith 109', 'MWF0700+50', '', Listing('', None, None, None, None, None, None), None),
        block_sessions)
    if end_marker is None:
        raise RuntimeError('could not create the schedule end marker')
    new.append(end_marker)
    new.sort(key=lambda row: (row[SUBJECT], row[COURSE], row[SECTION], row[DAYS] if len(row[DAYS]) > 1 else '~'+row[DAYS], row[BEGTIME]))
    out = merge(old, new)
    write_xlsx(args.output, out, root)

if __name__ == '__main__':
    try:
        main()
    except (OSError, ValueError) as error:
        raise SystemExit(f'format-schedule: {error}') from None
