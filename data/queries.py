from collections.abc import Sequence
from dataclasses import dataclass
from enum import Enum, auto
from functools import wraps
import math
import sqlite3
from typing import Callable, Concatenate, TypeVar, Optional, ParamSpec, Protocol

MIN_PREF_PRIORITY = 10

# Omitted credits can use a fixed catalog value. Explicit None records unknown credits.
class CreditDefault(Enum):
    CATALOG = auto()


@dataclass
class FacultyPreferences:
    pass

@dataclass
class WantSameDayOffAs(FacultyPreferences):
    other_faculty: str

    def __post_init__(self) -> None:
        if not self.other_faculty.strip():
            raise ValueError('a shared day off requires another faculty member')

@dataclass
class WantADayOff(FacultyPreferences):
    pass

@dataclass
class DoNotWantADayOff(FacultyPreferences):
    pass

@dataclass
class WantClassesEvenlySpreadAcrossDays(FacultyPreferences):
    pass

@dataclass
class WantBackToBackClassesInTheSameRoom(FacultyPreferences):
    pass

@dataclass
class WantClassesPackedIntoAsFewRoomsAsPossible(FacultyPreferences):
    pass

@dataclass
class AvoidGapBetweenClassClustersShorterThan(FacultyPreferences):
    minutes: int|str

    def __post_init__(self) -> None:
        self.minutes = parse_minutes(self.minutes)
        assert(type(self.minutes) is int and self.minutes > 50 and self.minutes < 720)

@dataclass
class AvoidGapBetweenClassClustersLongerThan(FacultyPreferences):
    minutes: int|str

    def __post_init__(self) -> None:
        self.minutes = parse_minutes(self.minutes)
        assert(type(self.minutes) is int and self.minutes > 50 and self.minutes < 720)

@dataclass
class AvoidClassClusterShorterThan(FacultyPreferences):
    minutes: int|str

    def __post_init__(self) -> None:
        self.minutes = parse_minutes(self.minutes)
        assert(type(self.minutes) is int and self.minutes > 50 and self.minutes < 720)

@dataclass
class AvoidClassClusterLongerThan(FacultyPreferences):
    minutes: int|str

    def __post_init__(self) -> None:
        self.minutes = parse_minutes(self.minutes)
        assert(type(self.minutes) is int and self.minutes > 50 and self.minutes < 720)

@dataclass
class AvoidSectionInRooms(FacultyPreferences):
    section: str
    room_tags: list[str]

@dataclass
class AvoidSectionInTimeSlots(FacultyPreferences):
    section: str
    time_slot_tags: list[str]

@dataclass
class AvoidTimeSlot(FacultyPreferences):
    time_slot: str

@dataclass
class UnavailableTimeSlot:
    """Seed directive that subtracts the named meeting from weekly availability."""

    time_slot: str

@dataclass
class UseSameTimePattern(FacultyPreferences):
    sections: list[str]

class TimeInterval:
    """A half-open daily range in the recurring-week approximation of semester meetings."""

    def __init__(self, days: str, start_time: str | int, end_time: str | int):
        def minute_of_day(value: str | int) -> int:
            if isinstance(value, str):
                if len(value) != 4 or not value.isascii() or not value.isdigit() or int(value[2:]) >= 60:
                    raise ValueError(f'expected a four-digit HHMM time, got {value!r}')
                return int(value[:2]) * 60 + int(value[2:])
            return value

        # A cell is named for its start. Midnight closes the last cell of the day.
        start = minute_of_day(start_time)
        end = minute_of_day(end_time)
        if not 0 <= start < end <= 1440 or start % 5 or end % 5:
            raise ValueError(f'invalid five-minute range {start_time!r} to {end_time!r}')
        if not days:
            raise ValueError('availability requires at least one day')

        intervals: list[tuple[str, int, int]] = []
        previous_index = -1
        for day in days.upper():
            previous_index = 'MTWRFSU'.index(day, previous_index + 1)
            intervals.append( (day, start, end) )
        self.intervals = intervals

def parse_minutes(duration: str|int) -> int:
    if isinstance(duration, int):
        return duration
    n = 0
    digits = ''
    for ch in duration:
        match ch:
            case digit if digit.isdigit():
                digits += digit
            case 'h' if len(digits) > 0:
                n += int(digits) * 60
                digits = ''
            case 'm' if len(digits) > 0:
                n += int(digits)
                digits = ''
            case _:
                raise RuntimeError(f'malformed duration: {duration} should be of form 2h45m')
    assert(len(digits) == 0)
    return n

T = TypeVar('T')
P = ParamSpec('P')

# Define a protocol for objects with a rollback method
class RollbackSupport(Protocol):
    def rollback(self) -> None: ...

S = TypeVar('S', bound=RollbackSupport)

def rollback_on_exception(
    method: Callable[Concatenate[S, P], T],
) -> Callable[Concatenate[S, P], T]:
    @wraps(method)
    def wrapper(self: S, *args: P.args, **kwargs: P.kwargs) -> T:
        try:
            return method(self, *args, **kwargs)
        except Exception:
            self.rollback()
            raise
    return wrapper

class DB:
    def __init__(self, filename: str) -> None:
        self.db = sqlite3.connect(':memory:' if filename == ':memory:' else f'file:{filename}?mode=rw', uri=True)
        self.db.execute('PRAGMA busy_timeout = 10000')
        self.db.execute('PRAGMA foreign_keys = ON')
        self.db.execute('PRAGMA journal_mode = MEMORY')
        self.db.execute('PRAGMA locking_mode = NORMAL')
        #self.db.execute('PRAGMA synchronous = OFF')
        self.db.execute('PRAGMA temp_store = MEMORY')
        self.db.execute('PRAGMA mmap_size = 100000000')
        self.db.execute('BEGIN')

    def rollback(self) -> None:
        self.db.rollback()

    @rollback_on_exception
    def make_term(self, term: str, start_date: str, end_date: str) -> None:
        self.db.execute('INSERT INTO terms VALUES (?, ?, ?)', (term, start_date, end_date))

    @rollback_on_exception
    def make_holiday(self, holiday: str) -> None:
        self.db.execute('INSERT INTO holidays VALUES (?)', (holiday,))

    @rollback_on_exception
    def make_building(self, building: str) -> None:
        self.db.execute('INSERT INTO buildings VALUES (?)', (building,))

    @rollback_on_exception
    def make_room(self, room: str, capacity: int, room_tags: list[str]) -> None:
        self.db.execute('INSERT INTO rooms VALUES (?, ?)', (room, capacity))
        for room_tag in list(room_tags) + [room]:
            (n,) = self.db.execute('SELECT COUNT(1) FROM room_tags WHERE room_tag = ?', (room_tag,)).fetchone()
            if n == 0:
                self.db.execute('INSERT INTO room_tags VALUES (?)', (room_tag,))
            self.db.execute('INSERT INTO rooms_room_tags VALUES (?, ?)', (room_tag, room))

    @rollback_on_exception
    def make_time_slot(self, time_slot: str, time_slot_tags: list[str]) -> None:
        self.db.execute('INSERT INTO time_slots VALUES (?)', (time_slot,))
        for time_slot_tag in list(time_slot_tags) + [time_slot]:
            (n,) = self.db.execute('SELECT COUNT(1) FROM time_slot_tags WHERE time_slot_tag = ?', (time_slot_tag,)).fetchone()
            if n == 0:
                self.db.execute('INSERT INTO time_slot_tags VALUES (?)', (time_slot_tag,))
            self.db.execute('INSERT INTO time_slots_time_slot_tags VALUES (?, ?)', (time_slot_tag, time_slot))

    @rollback_on_exception
    def make_department(self, department: str) -> None:
        self.db.execute('INSERT INTO departments VALUES (?)', (department,))

    def _update_availability(self, faculty: str, intervals: list[TimeInterval], *, subtract: bool = False) -> None:
        if not intervals:
            return

        week = 'MTWRFSU'
        all_intervals: list[list[bool]] = [
            [False for interval in range(24*60//5)] for day in range(7)
        ]

        def set_interval(day_letter: str, start_time: int, end_time: int, value: bool) -> None:
            day_n = week.index(day_letter)
            for interval in range(start_time//5, end_time//5):
                all_intervals[day_n][interval] = value

        # get existing intervals from the db
        rows = self.db.execute('SELECT day_of_week, start_time, duration FROM faculty_availability WHERE faculty = ?', (faculty,)).fetchall()
        for (day_letter, start_time, duration) in rows:
            set_interval(day_letter, start_time, start_time+duration, True)

        # Apply all additions or subtractions to the same weekly coverage.
        for avail in intervals:
            for (day_letter, start_time, end_time) in avail.intervals:
                set_interval(day_letter, start_time, end_time, not subtract)

        # consolidate everything into database format
        entries: list[tuple[str, int, int]] = []
        for (letter, cells) in zip(week, all_intervals):
            start_minute = 0
            prev = False
            for (minute, is_available) in zip(range(0, 24*60, 5), cells):
                if is_available == prev:
                    continue
                if prev:
                    # end of a range
                    entries.append((letter, start_minute, minute))
                if is_available:
                    start_minute = minute
                prev = is_available
            if prev:
                # The final five-minute cell starts at 23:55 and ends at 24:00.
                entries.append((letter, start_minute, 24 * 60))

        # blow away old intervals
        self.db.execute('DELETE FROM faculty_availability WHERE faculty = ?', (faculty,))

        # insert new
        for (letter, start_minute, end_minute) in entries:
            duration = end_minute - start_minute
            self.db.execute('INSERT INTO faculty_availability VALUES (?, ?, ?, ?)', (faculty, letter, start_minute, duration))

    @rollback_on_exception
    def make_faculty(
        self, faculty: str, department: str, available: list[TimeInterval], *,
        faculty_id: str | None = None, phone: str | None = None,
        minimum_workload_credits: float | None = None, maximum_workload_credits: float | None = None,
    ) -> None:
        self.db.execute(
            'INSERT INTO faculty (faculty, affiliation, faculty_id, phone, minimum_workload_credits, maximum_workload_credits) '
            'VALUES (?, ?, ?, ?, ?, ?)',
            (faculty, department, faculty_id, phone, minimum_workload_credits, maximum_workload_credits),
        )
        self._update_availability(faculty, available)

    @rollback_on_exception
    def faculty_preferences(self, faculty: str, days_to_check: str, *prefs: FacultyPreferences | UnavailableTimeSlot) -> None:
        self.db.execute('INSERT INTO faculty_preference_lists VALUES (?, ?)', (faculty, days_to_check))
        removed: list[TimeInterval] = []
        position = 0
        for request in prefs:
            if isinstance(request, UnavailableTimeSlot):
                row = self.db.execute(
                    'SELECT days, start_time, duration FROM time_slots WHERE time_slot = ?', (request.time_slot,)
                ).fetchone()
                if row is None:
                    raise ValueError(f'{faculty}: unknown time slot {request.time_slot!r} in availability edit')
                days, start, duration = row
                removed.append(TimeInterval(days, start, start + duration))
                continue

            position += 1
            # Order belongs to the request; a multi-target request occupies one position.
            section = request.section if isinstance(request, (AvoidSectionInRooms, AvoidSectionInTimeSlots)) else None
            slot = request.time_slot if isinstance(request, AvoidTimeSlot) else None
            partner = request.other_faculty if isinstance(request, WantSameDayOffAs) else None
            minutes = request.minutes if isinstance(request, (
                AvoidGapBetweenClassClustersShorterThan, AvoidGapBetweenClassClustersLongerThan,
                AvoidClassClusterShorterThan, AvoidClassClusterLongerThan,
            )) else None

            cursor = self.db.execute(
                'INSERT INTO faculty_preference_requests (faculty, position, kind, section, time_slot, other_faculty, minutes) '
                'VALUES (?, ?, ?, ?, ?, ?, ?)',
                (faculty, position, type(request).__name__, section, slot, partner, minutes),
            )
            # Store membership separately so reordering or deleting a request is atomic.
            match request:
                case AvoidSectionInRooms(_, tags):
                    self.db.executemany('INSERT INTO preference_room_tags VALUES (?, ?)',
                                        [(cursor.lastrowid, tag) for tag in set(tags)])
                case AvoidSectionInTimeSlots(_, tags):
                    self.db.executemany('INSERT INTO preference_time_slot_tags VALUES (?, ?)',
                                        [(cursor.lastrowid, tag) for tag in set(tags)])
                case UseSameTimePattern(sections):
                    self.db.executemany('INSERT INTO preference_sections VALUES (?, ?)',
                                        [(cursor.lastrowid, section) for section in set(sections)])

        self._update_availability(faculty, removed, subtract=True)

    def validate_shared_day_off_preferences(self) -> None:
        rows: list[tuple[str, str, str | None, str | None, int, int, int]] = self.db.execute('''
            SELECT request.faculty, request.other_faculty, owner.days_to_check, partner.days_to_check,
                EXISTS (SELECT 1 FROM faculty_shared_day_off_preferences AS reciprocal
                    WHERE reciprocal.faculty = request.other_faculty
                      AND reciprocal.other_faculty = request.faculty),
                EXISTS (SELECT 1 FROM faculty_sections_to_be_scheduled AS sections
                    WHERE sections.faculty = request.faculty),
                EXISTS (SELECT 1 FROM faculty_sections_to_be_scheduled AS sections
                    WHERE sections.faculty = request.other_faculty)
            FROM faculty_shared_day_off_preferences AS request
            LEFT JOIN faculty_preferences AS owner ON owner.faculty = request.faculty
            LEFT JOIN faculty_preferences AS partner ON partner.faculty = request.other_faculty
        ''').fetchall()
        for faculty, partner, days, partner_days, reciprocal, owner_sections, partner_sections in rows:
            label = f'{faculty} and {partner}: shared day off'
            if not reciprocal:
                raise ValueError(f'{label} requires reciprocal preferences')
            if days is None or partner_days is None or days != partner_days or len(days) < 2:
                raise ValueError(f'{label} requires the same set of at least two representative days')
            if not owner_sections or not partner_sections:
                raise ValueError(f'{label} requires schedulable sections for both faculty')

    @rollback_on_exception
    def make_course_format(
        self, course_format: str, *, workload_multiplier: float | None = None,
        meeting_time_multiplier: float | None = None, has_scheduled_meetings: bool | None = None,
    ) -> None:
        self.db.execute(
            'INSERT INTO course_formats (course_format, workload_multiplier, meeting_time_multiplier, has_scheduled_meetings) '
            'VALUES (?, ?, ?, ?)',
            (course_format, workload_multiplier, meeting_time_multiplier, has_scheduled_meetings),
        )

    @rollback_on_exception
    def make_course(
        self,
        department: str,
        course: str,
        course_name: str,
        minimum_credit_hours: float,
        maximum_credit_hours: float,
        *, course_format: str | None = None,
    ) -> None:
        self.db.execute(
            'INSERT INTO courses (course, department, course_name, minimum_credit_hours, maximum_credit_hours, course_format) '
            'VALUES (?, ?, ?, ?, ?, ?)',
            (course, department, course_name, minimum_credit_hours, maximum_credit_hours, course_format),
        )

    @rollback_on_exception
    def add_course_rotation(self, course: str, rotation: str) -> None:
        self.db.execute('INSERT INTO course_rotations VALUES (?, ?)', (course, rotation))

    @rollback_on_exception
    def add_prereqs(self, course: str, prereqs: list[str]) -> None:
        for elt in prereqs:
            self.db.execute('INSERT INTO prereqs VALUES (?, ?)', (course, elt))

    @rollback_on_exception
    def add_coreqs(self, course: str, coreqs: list[str]) -> None:
        for elt in coreqs:
            self.db.execute('INSERT INTO coreqs VALUES (?, ?)', (course, elt))

    @rollback_on_exception
    def make_section_with_no_faculty(
        self,
        section: str,
        *tags: str,
        credit_hours: float | None | CreditDefault = CreditDefault.CATALOG,
        workload_factor: float | None = None,
        seats_capacity: int | None = None,
        waitlist_capacity: int | None = None,
        campus: str | None = None,
    ) -> None:
        course, separator, section_number = section.rpartition('-')
        if not separator or not section_number:
            raise RuntimeError(f'section {section!r} must contain a course and section number')
        row = self.db.execute(
            'SELECT minimum_credit_hours, maximum_credit_hours FROM courses WHERE course = ?',
            (course,),
        ).fetchone()
        if row is None:
            raise RuntimeError(f'section {section!r} uses unknown course {course!r}')
        minimum_credit_hours, maximum_credit_hours = row
        if isinstance(credit_hours, CreditDefault):
            credit_hours = minimum_credit_hours if minimum_credit_hours == maximum_credit_hours else None
        if credit_hours is not None:
            if isinstance(credit_hours, bool) or not isinstance(credit_hours, (int, float)):
                raise RuntimeError(f'section {section!r} credit_hours must be a number')
            credit_hours = float(credit_hours)
            if not math.isfinite(credit_hours):
                raise RuntimeError(f'section {section!r} credit_hours must be finite')
            if not minimum_credit_hours <= credit_hours <= maximum_credit_hours:
                raise RuntimeError(
                    f'section {section!r} credit_hours {credit_hours:g} is outside the catalog '
                    f'range {minimum_credit_hours:g}-{maximum_credit_hours:g}'
                )
        self.db.execute(
            'INSERT INTO sections (section, credit_hours, workload_factor, seats_capacity, waitlist_capacity, campus) '
            'VALUES (?, ?, ?, ?, ?, ?)',
            (section, credit_hours, workload_factor, seats_capacity, waitlist_capacity, campus),
        )
        for tag in tags:
            (room_tags,) = self.db.execute('SELECT COUNT(1) FROM room_tags WHERE room_tag = ?', (tag,)).fetchone()
            (time_slot_tags,) = self.db.execute('SELECT COUNT(1) FROM time_slot_tags WHERE time_slot_tag = ?', (tag,)).fetchone()
            if room_tags == 0 and time_slot_tags == 0:
                # try creating a new time slot to match (this will validate the name)
                self.make_time_slot(tag, [])
                time_slot_tags += 1
                #print(f'created new time slot: {tag}')
            elif room_tags > 0 and time_slot_tags > 0:
                raise RuntimeError(f'section {section} tag "{tag}" found as both room_tag and time_slot_tag, unable to proceed')

            if room_tags > 0:
                self.db.execute('INSERT INTO section_room_tags VALUES (?, ?)', (section, tag))
            elif time_slot_tags > 0:
                self.db.execute('INSERT INTO section_time_slot_tags VALUES (?, ?)', (section, tag))

    @rollback_on_exception
    def assign_faculty_to_existing_section(self, faculty: str, section: str) -> None:
        if self.db.execute('SELECT 1 FROM supplemental_instruction WHERE section = ?', (section,)).fetchone():
            raise ValueError('supplemental instruction cannot have assigned faculty')
        self.db.execute('INSERT INTO faculty_sections VALUES (?, ?)', (faculty, section))

    @rollback_on_exception
    def add_supplemental_instruction(self, primary: str, supplemental: str) -> None:
        rows = self.db.execute(
            'SELECT section, course FROM sections WHERE section IN (?, ?)',
            (primary, supplemental),
        ).fetchall()
        if len(rows) != 2 or rows[0][1] != rows[1][1]:
            raise ValueError('supplemental instruction must reference two distinct sections of the same course')
        if self.db.execute('SELECT 1 FROM faculty_sections WHERE section = ?', (supplemental,)).fetchone():
            raise ValueError('supplemental instruction cannot have assigned faculty')
        self.db.execute('INSERT INTO supplemental_instruction VALUES (?, ?)', (supplemental, primary))

    @rollback_on_exception
    def make_faculty_section(
        self,
        faculty: str,
        section: str,
        *tags: str,
        credit_hours: float | None | CreditDefault = CreditDefault.CATALOG,
        workload_factor: float | None = None,
        seats_capacity: int | None = None,
        waitlist_capacity: int | None = None,
        campus: str | None = None,
    ) -> None:
        self.make_section_with_no_faculty(
            section, *tags, credit_hours=credit_hours, workload_factor=workload_factor,
            seats_capacity=seats_capacity, waitlist_capacity=waitlist_capacity, campus=campus,
        )
        self.assign_faculty_to_existing_section(faculty, section)

    @rollback_on_exception
    def add_cross_listing(self, primary: str, sections: list[str]) -> None:
        if len(sections) < 1:
            raise RuntimeError('add_cross_listing needs at least two sections to cross list')
        self.db.execute('INSERT INTO cross_listings VALUES (?)', (primary,))
        for section in sections:
            self.db.execute('INSERT INTO cross_listing_sections VALUES (?, ?)', (section, primary))

    @rollback_on_exception
    def add_anti_conflict(self, priority: int, single: str, group: list[str]) -> None:
        if len(group) < 1:
            raise RuntimeError('add_anti_conflict needs at least one section in the group')
        self.db.execute('INSERT INTO anti_conflicts VALUES (?, ?)', (single, int(priority)))
        for elt in group:
            if '-' not in elt:
                self.db.execute('INSERT INTO anti_conflict_courses VALUES (?, ?)', (single, elt))
            else:
                self.db.execute('INSERT INTO anti_conflict_sections VALUES (?, ?)', (single, elt))

    @rollback_on_exception
    def make_program(self, program: str, department: str) -> None:
        self.db.execute('INSERT INTO programs VALUES (?, ?)', (program, department))

    @rollback_on_exception
    def make_conflict(self, program: str, conflict_name: str, conflict_priority: Optional[int], boost: str, courses: list[str], *, include: Sequence[str] = ()) -> None:
        if boost not in ('boost', 'reduce'):
            raise RuntimeError(f'make_conflict: {program} {conflict_name}: boost option must be "boost" or "reduce"')
        if boost == 'boost' and conflict_priority is None:
            raise RuntimeError(f'make_conflict: {program} {conflict_name}: cannot "boost" with priority None')
        if conflict_priority is not None and (conflict_priority < 0 or conflict_priority >= MIN_PREF_PRIORITY):
            raise RuntimeError(f'make_conflict: {program} {conflict_name}: conflict priority option must be None or between 0 and {MIN_PREF_PRIORITY-1}')

        self.db.execute('INSERT INTO conflicts VALUES (?, ?, ?, ?)', (program, conflict_name, conflict_priority, boost == 'boost'))

        # Includes retain references to existing groups in this program. SQL
        # expands membership transitively and applies this group's rule settings.
        for included_name in include:
            if self.db.execute('SELECT 1 FROM conflicts WHERE program = ? AND conflict_name = ?', (program, included_name)).fetchone() is None:
                raise ValueError(f'make_conflict: {program} {conflict_name}: no included group "{included_name}" found')
            self.db.execute('INSERT INTO conflict_includes VALUES (?, ?, ?)', (program, conflict_name, included_name))

        for elt in courses:
            if '-' not in elt:
                (n,) = self.db.execute('SELECT COUNT(1) FROM courses WHERE course = ?', (elt,)).fetchone()
                if n == 0:
                    print(f'make_conflict error: "{program}" "{conflict_name}": no course "{elt}" found, skipping')
                else:
                    self.db.execute('INSERT INTO conflict_courses VALUES (?, ?, ?)', (program, conflict_name, elt))
            else:
                self.db.execute('INSERT INTO conflict_sections VALUES (?, ?, ?)', (program, conflict_name, elt))

    @rollback_on_exception
    def add_multiple_section_override(self, course: str, override_section_count: int) -> None:
        self.db.execute('INSERT INTO multiple_section_overrides VALUES (?, ?)', (course, override_section_count))
