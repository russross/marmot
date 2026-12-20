use super::input::*;
use super::solver::*;
use std::borrow::Cow;
use std::fmt;
use std::fmt::Write;
use std::ops;

//
//
// Scoring data
// The score vector, and scoring criteria, score penalties, etc.
//
//

pub type ScoreLevel = i16;
pub const MAX_PRIORITY: u8 = 49;
pub const PRIORITY_LEVELS: usize = MAX_PRIORITY as usize + 1;
pub const LEVEL_FOR_UNPLACED_SECTION: u8 = 0;
pub const LEVEL_FOR_HARD_CONFLICT: u8 = 0;
pub const START_LEVEL_FOR_PREFERENCES: u8 = 10;

const _: () = assert!(START_LEVEL_FOR_PREFERENCES <= MAX_PRIORITY);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Score {
    pub levels: [ScoreLevel; PRIORITY_LEVELS],
}

// a score criterion to be checked when a section or one of its
// neighbors is moved
#[derive(Clone)]
pub enum Criterion {
    OfferingConflict {
        priority: u8,
        first: Vec<usize>,
        second: Vec<usize>,
    },
    SoftConflict {
        priority: u8,
        sections: [usize; 2],
    },
    AntiConflict {
        priority: u8,
        single: usize,
        group: Vec<usize>,
    },
    RoomPreference {
        section: usize,
        rooms_with_priorities: Vec<RoomWithPriority>,
    },
    TimeSlotPreference {
        section: usize,
        time_slots_with_priorities: Vec<TimeSlotWithPriority>,
    },
    FacultyPreference {
        faculty: usize,
        sections: Vec<usize>,
        days_to_check: Days,
        days_off: Option<(u8, usize)>,
        evenly_spread: Option<u8>,
        no_room_switch: Option<u8>,
        too_many_rooms: Option<(u8, usize)>,
        max_gap_within_cluster: Duration,
        distribution_intervals: Vec<DistributionInterval>,
    },
    SectionsWithDifferentTimePatterns {
        priority: u8,
        sections: Vec<usize>,
    },
    SharedDayOffPreference {
        faculty: [usize; 2],
        sections: Vec<usize>,
        days_to_check: Days,
        stated_priorities: [u8; 2],
        priority: u8,
    },
    OwnedFacultyPreference(FacultyPreference),
}

#[derive(Clone)]
pub struct FacultyPreference {
    pub faculty: usize,
    pub sections: Vec<usize>,
    pub stated_priority: u8,
    pub priority: u8,
    pub kind: FacultyPreferenceKind,
}

#[derive(Clone)]
pub enum FacultyPreferenceKind {
    AvoidRooms { section: usize, rooms: Vec<usize> },
    AvoidTimeSlots { section: usize, time_slots: Vec<usize> },
    DaysOff { days_to_check: Days, desired: usize },
    SameDayOffAs { other_faculty: usize, days_to_check: Days },
    EvenlySpread { days_to_check: Days },
    NoRoomSwitch { days_to_check: Days, max_gap: Duration },
    TooManyRooms { desired_max_rooms: usize },
    TooManyRoomsInBlocks { limits: [usize; 2] },
    GapTooLong { days_to_check: Days, duration: Duration, max_gap: Duration },
    GapTooShort { days_to_check: Days, duration: Duration, max_gap: Duration },
    ClusterTooLong { days_to_check: Days, duration: Duration, max_gap: Duration },
    ClusterTooShort { days_to_check: Days, duration: Duration, max_gap: Duration },
    TimePatternMatch { sections: Vec<usize> },
}

#[derive(Clone, Debug)]
pub enum DistributionInterval {
    GapTooShort { priority: u8, duration: Duration },
    GapTooLong { priority: u8, duration: Duration },
    ClusterTooShort { priority: u8, duration: Duration },
    ClusterTooLong { priority: u8, duration: Duration },
}

/// Compare an observed duration against every bound of the same kind. Exact
/// equality satisfies a bound. The strongest applicable rank wins ties.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntervalKind {
    ShortGap,
    LongGap,
    LongCluster,
}

impl IntervalKind {
    pub fn priority(self, bounds: &[DistributionInterval], actual: Duration) -> Option<u8> {
        bounds
            .iter()
            .filter_map(|bound| match (self, bound) {
                (Self::ShortGap, DistributionInterval::GapTooShort { priority, duration }) if actual < *duration => {
                    Some(*priority)
                }
                (Self::LongGap, DistributionInterval::GapTooLong { priority, duration }) if actual > *duration => {
                    Some(*priority)
                }
                (Self::LongCluster, DistributionInterval::ClusterTooLong { priority, duration })
                    if actual > *duration =>
                {
                    Some(*priority)
                }
                _ => None,
            })
            .min()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Penalty {
    OfferingConflict {
        priority: u8,
        pairs: Vec<[usize; 2]>,
    },
    SoftConflict {
        priority: u8,
        sections: [usize; 2],
    },
    AntiConflict {
        priority: u8,
        single: usize,
        group: Vec<usize>,
    },
    RoomPreference {
        priority: u8,
        faculty: Option<usize>,
        section: usize,
        room: usize,
    },
    TimeSlotPreference {
        priority: u8,
        faculty: Option<usize>,
        section: usize,
        time_slot: usize,
    },
    ClusterTooShort {
        priority: u8,
        faculty: usize,
        duration: Duration,
    },
    ClusterTooLong {
        priority: u8,
        faculty: usize,
        duration: Duration,
    },
    GapTooShort {
        priority: u8,
        faculty: usize,
        duration: Duration,
    },
    GapTooLong {
        priority: u8,
        faculty: usize,
        duration: Duration,
    },
    DaysOff {
        priority: u8,
        faculty: usize,
        desired: usize,
        actual: usize,
    },
    SameDayOffAs {
        priority: u8,
        faculty: usize,
        other_faculty: usize,
    },
    SharedDayOff {
        priority: u8,
        faculty: [usize; 2],
    },
    DaysEvenlySpread {
        priority: u8,
        faculty: usize,
    },
    RoomSwitch {
        priority: u8,
        faculty: usize,
        sections: [usize; 2],
        rooms: [usize; 2],
    },
    RoomCount {
        priority: u8,
        faculty: usize,
        desired: usize,
        actual: usize,
    },
    SectionsWithDifferentTimePatterns {
        priority: u8,
        faculty: Option<usize>,
        sections: Vec<usize>,
        time_slots: Vec<usize>,
    },
}

impl Score {
    pub fn new() -> Self {
        Score { levels: [0; PRIORITY_LEVELS] }
    }

    pub fn is_zero(&self) -> bool {
        self.levels.iter().all(|&level| level == 0)
    }

    pub fn unplaced(&self) -> ScoreLevel {
        self.levels[LEVEL_FOR_UNPLACED_SECTION as usize]
    }

    pub fn is_placed(&self) -> bool {
        self.levels[LEVEL_FOR_UNPLACED_SECTION as usize] == 0
    }

    pub fn first_nonzero(&self) -> u8 {
        for (i, &val) in self.levels.iter().enumerate() {
            if val != 0 {
                return i as u8;
            }
        }
        self.levels.len() as u8
    }

    pub fn first_non_optimum(&self, ignore_up_to: u8) -> u8 {
        for (i, &val) in self.levels.iter().enumerate().skip(ignore_up_to as usize) {
            if val != 0 {
                return i as u8;
            }
        }
        self.levels.len() as u8
    }

    pub fn sortable(&self) -> String {
        // make a string that sorts better scores earlier
        let mut s = String::new();
        if self.is_zero() {
            write!(&mut s, "<<00:00>>").unwrap();
        } else {
            let mut sep = "";
            write!(&mut s, "<<").unwrap();
            for (level, &count) in self.levels.iter().enumerate() {
                if count != 0 {
                    write!(&mut s, "{sep}{:02}×{count:02}", 99 - level).unwrap();
                    sep = ",";
                }
            }
            write!(&mut s, ">>").unwrap();
        }
        s
    }
}

impl Default for Score {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for Score {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_zero() {
            write!(f, "zero")
        } else {
            let mut sep = "";
            write!(f, "<")?;
            for (level, &count) in self.levels.iter().enumerate() {
                if count != 0 {
                    write!(f, "{sep}{level}×{count}")?;
                    sep = ",";
                }
            }
            write!(f, ">")
        }
    }
}

impl ops::Add for Score {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        let mut out = Score { levels: [0; PRIORITY_LEVELS] };
        for i in 0..PRIORITY_LEVELS {
            out.levels[i] = self.levels[i] + rhs.levels[i];
        }
        out
    }
}

impl ops::Add<u8> for Score {
    type Output = Self;

    fn add(self, rhs: u8) -> Self {
        let mut out = self;
        out.levels[rhs as usize] += 1;
        out
    }
}

impl ops::AddAssign for Score {
    fn add_assign(&mut self, rhs: Self) {
        for i in 0..PRIORITY_LEVELS {
            self.levels[i] += rhs.levels[i];
        }
    }
}

impl ops::AddAssign<u8> for Score {
    fn add_assign(&mut self, rhs: u8) {
        self.levels[rhs as usize] += 1;
    }
}

impl ops::Sub for Score {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        let mut out = Score { levels: [0; PRIORITY_LEVELS] };
        for i in 0..PRIORITY_LEVELS {
            out.levels[i] = self.levels[i] - rhs.levels[i];
        }
        out
    }
}

impl ops::SubAssign for Score {
    fn sub_assign(&mut self, rhs: Self) {
        for i in 0..PRIORITY_LEVELS {
            self.levels[i] -= rhs.levels[i];
        }
    }
}

impl ops::SubAssign<u8> for Score {
    fn sub_assign(&mut self, rhs: u8) {
        self.levels[rhs as usize] -= 1;
    }
}

/// Placement dependencies and the local timetable sampled for preference balancing.
pub trait CriterionDomain {
    fn placement_domain(&self) -> Vec<usize>;

    fn balancing_domain(&self, _input: &Input) -> Vec<usize> {
        self.placement_domain()
    }
}

impl CriterionDomain for Criterion {
    fn placement_domain(&self) -> Vec<usize> {
        let mut domain = match self {
            Criterion::OfferingConflict { first, second, .. } => first.iter().chain(second).copied().collect(),
            Criterion::SoftConflict { sections, .. } => sections.to_vec(),

            Criterion::AntiConflict { single, group, .. } => {
                let mut lst = group.clone();
                lst.push(*single);
                lst
            }

            Criterion::RoomPreference { section, .. } => vec![*section],

            Criterion::TimeSlotPreference { section, .. } => vec![*section],

            Criterion::FacultyPreference { sections, .. } => sections.clone(),

            Criterion::SectionsWithDifferentTimePatterns { sections, .. } => sections.clone(),

            Criterion::SharedDayOffPreference { sections, .. } => sections.clone(),

            Criterion::OwnedFacultyPreference(preference) => match &preference.kind {
                FacultyPreferenceKind::AvoidRooms { section, .. }
                | FacultyPreferenceKind::AvoidTimeSlots { section, .. } => vec![*section],
                FacultyPreferenceKind::TimePatternMatch { sections } => sections.clone(),
                _ => preference.sections.clone(),
            },
        };
        domain.sort_unstable();
        domain.dedup();
        domain
    }

    fn balancing_domain(&self, input: &Input) -> Vec<usize> {
        // Each ranked list is sampled on its owner's full timetable. Reciprocal
        // lists combine those samples at their shared preference tier.
        match self {
            Criterion::OwnedFacultyPreference(preference) => input.faculty[preference.faculty].sections.clone(),
            _ => self.placement_domain(),
        }
    }
}

impl Criterion {
    pub fn get_culpable_sections(&self) -> Vec<usize> {
        self.placement_domain()
    }

    pub fn check(&self, input: &Input, schedule: &Schedule) -> Vec<Penalty> {
        if let Self::OwnedFacultyPreference(preference) = self {
            return preference.check(input, schedule);
        }
        if self.spans_preference_blocks(input) {
            let mut penalties = Vec::new();
            for half in SectionBlock::HALVES {
                for penalty in self.check_in_half(input, schedule, Some(half)) {
                    if !penalties.iter().any(|prior: &Penalty| prior.get_priority() == penalty.get_priority()) {
                        penalties.push(penalty);
                    }
                }
            }
            return penalties;
        }
        self.check_in_half(input, schedule, None)
    }

    pub(crate) fn spans_preference_blocks(&self, input: &Input) -> bool {
        if input.section_blocks.is_empty() {
            return false;
        }
        match self {
            Self::FacultyPreference { sections, .. } | Self::SectionsWithDifferentTimePatterns { sections, .. } => {
                input.spans_blocks(sections.iter().copied())
            }
            Self::SharedDayOffPreference { faculty, .. } => {
                input.spans_blocks(faculty.iter().flat_map(|&member| input.faculty[member].sections.iter().copied()))
            }
            Self::OwnedFacultyPreference(preference) => preference.spans_blocks(input),
            _ => false,
        }
    }

    #[cfg(feature = "sat")]
    pub(crate) fn preference_priorities(&self) -> Vec<u8> {
        let mut priorities = match self {
            Self::OwnedFacultyPreference(preference) => vec![preference.priority],
            Self::SharedDayOffPreference { priority, .. }
            | Self::SectionsWithDifferentTimePatterns { priority, .. } => vec![*priority],
            Self::FacultyPreference {
                days_off,
                evenly_spread,
                no_room_switch,
                too_many_rooms,
                distribution_intervals,
                ..
            } => {
                let scalar = [
                    days_off.map(|(priority, _)| priority),
                    *evenly_spread,
                    *no_room_switch,
                    too_many_rooms.map(|(priority, _)| priority),
                ];
                scalar
                    .into_iter()
                    .flatten()
                    .chain(distribution_intervals.iter().map(|bound| match bound {
                        DistributionInterval::GapTooShort { priority, .. }
                        | DistributionInterval::GapTooLong { priority, .. }
                        | DistributionInterval::ClusterTooShort { priority, .. }
                        | DistributionInterval::ClusterTooLong { priority, .. } => *priority,
                    }))
                    .collect()
            }
            _ => Vec::new(),
        };
        priorities.sort_unstable();
        priorities.dedup();
        priorities
    }

    #[cfg(feature = "sat")]
    pub(crate) fn preference_uses_rooms(&self) -> bool {
        match self {
            Self::FacultyPreference { no_room_switch, too_many_rooms, .. } => {
                no_room_switch.is_some() || too_many_rooms.is_some()
            }
            Self::OwnedFacultyPreference(preference) => matches!(
                preference.kind,
                FacultyPreferenceKind::NoRoomSwitch { .. }
                    | FacultyPreferenceKind::TooManyRooms { .. }
                    | FacultyPreferenceKind::TooManyRoomsInBlocks { .. }
            ),
            _ => false,
        }
    }

    pub(crate) fn check_in_half(&self, input: &Input, schedule: &Schedule, half: Option<SectionBlock>) -> Vec<Penalty> {
        match self {
            Criterion::OfferingConflict { priority, first, second } => {
                let mut pairs = Vec::new();
                for &a in first {
                    let Some(x) = schedule.placements[a].time_slot else { continue };
                    for &b in second {
                        if a != b
                            && let Some(y) = schedule.placements[b].time_slot
                            && input.meetings_overlap(a, x, b, y)
                        {
                            pairs.push([a, b]);
                        }
                    }
                }
                if pairs.is_empty() {
                    Vec::new()
                } else {
                    vec![Penalty::OfferingConflict { priority: *priority, pairs }]
                }
            }
            &Criterion::SoftConflict { priority, sections: [section, other] } => {
                let Some(my_time_slot) = schedule.placements[section].time_slot else {
                    return Vec::new();
                };

                // check for placement of the conflicting section
                let Some(other_time_slot) = schedule.placements[other].time_slot else {
                    return Vec::new();
                };

                // we only care if there is an overlap
                if !input.meetings_overlap(section, my_time_slot, other, other_time_slot) {
                    return Vec::new();
                }

                // if we make it this far, there is a soft conflict
                vec![Penalty::SoftConflict { priority, sections: [section, other] }]
            }

            Criterion::AntiConflict { priority, single, group } => {
                // grab the time slot of the single section
                let Some(single_time_slot) = schedule.placements[*single].time_slot else {
                    // single section is unplaced, move on
                    return Vec::new();
                };

                // only consider placed sections from the group
                let mut placed = Vec::new();
                for &elt in group {
                    if schedule.is_placed(elt) && input.block(*single).overlaps(input.block(elt)) {
                        placed.push(elt);
                    }
                }

                // no complaint if no members of the group are placed
                if placed.is_empty() {
                    return Vec::new();
                }

                // if any member of the group matches, we are okay
                if placed.iter().any(|&i| schedule.placements[i].time_slot == Some(single_time_slot)) {
                    return Vec::new();
                }
                vec![Penalty::AntiConflict { priority: *priority, single: *single, group: group.clone() }]
            }

            Criterion::RoomPreference { section, rooms_with_priorities } => {
                // get our room
                if let Some(my_room) = schedule.placements[*section].room {
                    for &RoomWithPriority { room, priority } in rooms_with_priorities {
                        if room == my_room {
                            // record the priority and stop looking
                            return vec![Penalty::RoomPreference { priority, faculty: None, section: *section, room }];
                        }
                    }
                }
                Vec::new()
            }

            Criterion::TimeSlotPreference { section, time_slots_with_priorities } => {
                // get our timeslot
                if let Some(my_time_slot) = schedule.placements[*section].time_slot {
                    for &TimeSlotWithPriority { time_slot, priority } in time_slots_with_priorities {
                        if time_slot == my_time_slot {
                            // record the priority and stop looking
                            return vec![Penalty::TimeSlotPreference {
                                priority,
                                faculty: None,
                                section: *section,
                                time_slot,
                            }];
                        }
                    }
                }
                Vec::new()
            }

            Criterion::FacultyPreference {
                faculty,
                sections,
                days_to_check,
                days_off,
                evenly_spread,
                no_room_switch,
                too_many_rooms,
                max_gap_within_cluster,
                distribution_intervals,
            } => {
                let sections = placed_sections_in_half(input, schedule, sections, half);
                if half.is_some() && sections.is_empty() {
                    return Vec::new();
                }
                let mut penalties = Vec::new();

                // for each day in days_to_check, a list of (start time, duration, maybe_room)
                // of sections scheduled on that day
                struct Interval {
                    start_time: Time,
                    end_time: Time,
                    section: usize,
                    maybe_room: Option<usize>,
                }
                let mut schedule_by_day = Vec::new();

                for day in 0..7 {
                    if days_to_check.contains(day) {
                        let mut day_schedule = Vec::new();
                        for &section in sections.iter() {
                            // find when the section was placed
                            let Some(time_slot) = schedule.placements[section].time_slot else {
                                continue;
                            };
                            let &TimeSlot { start_time, duration, days, .. } = &input.time_slots[time_slot];

                            // only consider sections scheduled on a day of interest
                            if !days.contains(day) {
                                continue;
                            }

                            day_schedule.push(Interval {
                                start_time,
                                end_time: start_time + duration,
                                section,
                                maybe_room: schedule.placements[section].room,
                            });
                        }

                        day_schedule.sort_unstable_by_key(|elt| elt.start_time);
                        schedule_by_day.push(day_schedule);
                    }
                }

                // now process the individual scoring criteria
                if let &Some((priority, desired)) = days_off {
                    let mut actual = 0;
                    for day_schedule in &schedule_by_day {
                        if day_schedule.is_empty() {
                            actual += 1;
                        }
                    }
                    if actual != desired {
                        penalties.push(Penalty::DaysOff { priority, faculty: *faculty, desired, actual });
                    }
                }

                if let &Some(priority) = evenly_spread {
                    let mut most = 0;
                    let mut fewest = usize::MAX;
                    for day_schedule in &schedule_by_day {
                        let count = day_schedule.len();

                        // ignore days with no classes
                        if count == 0 {
                            continue;
                        }

                        most = std::cmp::max(most, count);
                        fewest = std::cmp::min(fewest, count);
                    }

                    // comparing usize values, so avoid negatives
                    if most > fewest && most - fewest > 1 {
                        penalties.push(Penalty::DaysEvenlySpread { priority, faculty: *faculty });
                    }
                }

                if let Some(priority) = no_room_switch {
                    for day_schedule in &schedule_by_day {
                        for pair in day_schedule.windows(2) {
                            let (a, b) = (&pair[0], &pair[1]);

                            // are these back-to-back?
                            if b.start_time - a.end_time > *max_gap_within_cluster {
                                continue;
                            }

                            // are they both in rooms?
                            if let (Some(room_a), Some(room_b)) = (a.maybe_room, b.maybe_room) {
                                // are they different rooms?
                                if room_a == room_b {
                                    continue;
                                }

                                // is it possible for them to be in the same room without penalty?
                                if input.sections[a.section]
                                    .rooms
                                    .iter()
                                    .any(|rwp| rwp.priority.is_none() && input.sections[b.section].rooms.contains(rwp))
                                {
                                    penalties.push(Penalty::RoomSwitch {
                                        priority: *priority,
                                        faculty: *faculty,
                                        sections: [a.section, b.section],
                                        rooms: [room_a, room_b],
                                    });
                                }
                            }
                        }
                    }
                }

                if let &Some((priority, desired)) = too_many_rooms {
                    let mut rooms: Vec<usize> =
                        sections.iter().filter_map(|&section| schedule.placements[section].room).collect();
                    rooms.sort_unstable();
                    rooms.dedup();
                    if rooms.len() > desired {
                        penalties.push(Penalty::RoomCount {
                            priority,
                            faculty: *faculty,
                            desired,
                            actual: rooms.len(),
                        });
                    }
                }

                if !distribution_intervals.is_empty() {
                    for day_schedule in &schedule_by_day {
                        if day_schedule.is_empty() {
                            continue;
                        }
                        let mut clusters: Vec<(Time, Time)> = day_schedule
                            .chunk_by(|a, b| b.start_time - a.end_time <= *max_gap_within_cluster)
                            .map(|chunk| (chunk.first().unwrap().start_time, chunk.last().unwrap().end_time))
                            .collect();
                        let gaps: Vec<Duration> = clusters.windows(2).map(|pair| pair[1].0 - pair[0].1).collect();

                        // The shortest cluster consumes each minimum-length request's
                        // daily waiver. Upper bounds charge only the strongest rank.
                        clusters.sort_unstable_by_key(|elt| elt.1 - elt.0);
                        for (index, &(start_time, end_time)) in clusters.iter().enumerate() {
                            let actual = end_time - start_time;
                            if let Some(priority) = IntervalKind::LongCluster.priority(distribution_intervals, actual) {
                                penalties.push(Penalty::ClusterTooLong {
                                    priority,
                                    faculty: *faculty,
                                    duration: actual,
                                });
                            }
                            if index > 0 {
                                for interval in distribution_intervals {
                                    if let DistributionInterval::ClusterTooShort { priority, duration } = *interval
                                        && actual < duration
                                    {
                                        penalties.push(Penalty::ClusterTooShort {
                                            priority,
                                            faculty: *faculty,
                                            duration: actual,
                                        });
                                    }
                                }
                            }
                        }

                        for &actual in &gaps {
                            if let Some(priority) = IntervalKind::ShortGap.priority(distribution_intervals, actual) {
                                penalties.push(Penalty::GapTooShort { priority, faculty: *faculty, duration: actual });
                            }
                            if let Some(priority) = IntervalKind::LongGap.priority(distribution_intervals, actual) {
                                penalties.push(Penalty::GapTooLong { priority, faculty: *faculty, duration: actual });
                            }
                        }
                    }
                }

                penalties
            }

            Criterion::SectionsWithDifferentTimePatterns { priority, sections } => {
                let mut patterns = Vec::new();
                let mut scheduled_sections = Vec::new();
                let mut time_slots = Vec::new();
                for &section in placed_sections_in_half(input, schedule, sections, half).iter() {
                    if let Some(time_slot) = schedule.placements[section].time_slot {
                        patterns.push((input.time_slots[time_slot].days.len(), input.time_slots[time_slot].duration));
                        scheduled_sections.push(section);
                        time_slots.push(time_slot);
                    }
                }
                patterns.sort();
                patterns.dedup();
                if patterns.len() > 1 {
                    vec![Penalty::SectionsWithDifferentTimePatterns {
                        priority: *priority,
                        faculty: None,
                        sections: scheduled_sections,
                        time_slots,
                    }]
                } else {
                    Vec::new()
                }
            }

            &Criterion::SharedDayOffPreference { faculty, days_to_check, priority, .. } => {
                if shared_day_off_satisfied(input, schedule, faculty, days_to_check, half) {
                    Vec::new()
                } else {
                    vec![Penalty::SharedDayOff { priority, faculty }]
                }
            }

            Criterion::OwnedFacultyPreference(preference) => preference.check_in_half(input, schedule, half),
        }
    }

    pub fn debug(&self, input: &Input) -> String {
        let mut s = String::new();

        match self {
            Criterion::OfferingConflict { priority, first, second } => {
                let names = |members: &[usize]| {
                    members.iter().map(|&i| input.sections[i].name.as_str()).collect::<Vec<_>>().join(", ")
                };
                write!(&mut s, "{} and {} conflict at priority {priority}", names(first), names(second)).unwrap();
            }
            &Criterion::SoftConflict { priority, sections: [a, b] } => {
                write!(
                    &mut s,
                    "soft conflict: {} and {} with priority {}",
                    input.sections[a].name, input.sections[b].name, priority
                )
                .unwrap();
            }

            Criterion::AntiConflict { priority, single, group } => {
                write!(&mut s, "anticonflict:{} {} vs", priority, single).unwrap();
                let mut sep = " ";
                for &elt in group {
                    write!(&mut s, "{}{}", sep, input.sections[elt].name).unwrap();
                    sep = ", ";
                }
            }

            Criterion::RoomPreference { section, rooms_with_priorities } => {
                write!(&mut s, "rooms to avoid for {}:", input.sections[*section].name).unwrap();
                for &RoomWithPriority { room, priority } in rooms_with_priorities {
                    write!(&mut s, " {}:{}", input.rooms[room].name, priority).unwrap();
                }
            }

            Criterion::TimeSlotPreference { section, time_slots_with_priorities } => {
                write!(&mut s, "time slots to avoid for {}:", input.sections[*section].name).unwrap();
                for &TimeSlotWithPriority { time_slot, priority } in time_slots_with_priorities {
                    write!(&mut s, " {}:{}", input.time_slots[time_slot].name, priority).unwrap();
                }
            }

            Criterion::FacultyPreference {
                faculty,
                sections,
                days_to_check,
                days_off,
                evenly_spread,
                no_room_switch,
                too_many_rooms,
                max_gap_within_cluster: _max_gap_within_cluster,
                distribution_intervals,
            } => {
                write!(&mut s, "faculty preference: {} with [", input.faculty[*faculty].name).unwrap();
                let mut sep = "";
                for &section in sections {
                    write!(&mut s, "{}{}", sep, input.sections[section].name).unwrap();
                    sep = ",";
                }
                write!(&mut s, "] using days [").unwrap();
                sep = "";
                for day in days_to_check.into_iter() {
                    match day {
                        0 => write!(&mut s, "{sep}Mon"),
                        1 => write!(&mut s, "{sep}Tues"),
                        2 => write!(&mut s, "{sep}Wed"),
                        3 => write!(&mut s, "{sep}Thurs"),
                        4 => write!(&mut s, "{sep}Fri"),
                        5 => write!(&mut s, "{sep}Sat"),
                        6 => write!(&mut s, "{sep}Sun"),
                        _ => panic!("only 7 days in a week"),
                    }
                    .unwrap();
                    sep = ",";
                }
                writeln!(&mut s, ")").unwrap();

                if let &Some((priority, days)) = days_off {
                    writeln!(&mut s, "    {}: wants {} day{} off", priority, days, if days == 1 { "" } else { "s" })
                        .unwrap();
                }

                if let &Some(priority) = evenly_spread {
                    writeln!(&mut s, "    {}: wants classes evenly spread across days", priority).unwrap();
                }

                if let &Some(priority) = no_room_switch {
                    writeln!(&mut s, "    {}: wants no back-to-back room switches", priority).unwrap();
                }

                if let &Some((priority, desired)) = too_many_rooms {
                    writeln!(
                        &mut s,
                        "    {}: wants to only use {} room{}",
                        priority,
                        desired,
                        if desired == 1 { "" } else { "s" }
                    )
                    .unwrap();
                }

                for interval in distribution_intervals {
                    let (priority, kind, shortlong, duration) = match *interval {
                        DistributionInterval::GapTooShort { priority, duration } => {
                            (priority, "gap", "shorter", duration)
                        }
                        DistributionInterval::GapTooLong { priority, duration } => {
                            (priority, "gap", "longer", duration)
                        }
                        DistributionInterval::ClusterTooShort { priority, duration } => {
                            (priority, "cluster", "shorter", duration)
                        }
                        DistributionInterval::ClusterTooLong { priority, duration } => {
                            (priority, "cluster", "longer", duration)
                        }
                    };
                    writeln!(&mut s, "    {}: {} should not be {} than {}", priority, kind, shortlong, duration)
                        .unwrap();
                }
            }

            Criterion::SectionsWithDifferentTimePatterns { priority, sections } => {
                write!(&mut s, "{}: want ", priority).unwrap();
                let mut sep = "";
                for &section in sections {
                    write!(&mut s, "{}{}", sep, input.sections[section].name).unwrap();
                    sep = " and ";
                }
                write!(&mut s, " to have the same time pattern").unwrap();
            }

            Criterion::SharedDayOffPreference { faculty, stated_priorities, priority, .. } => {
                write!(
                    &mut s,
                    "{} (stated {} and {}): {} and {} want one matching day off",
                    priority,
                    stated_priorities[0],
                    stated_priorities[1],
                    input.faculty[faculty[0]].name,
                    input.faculty[faculty[1]].name,
                )
                .unwrap();
            }

            Criterion::OwnedFacultyPreference(preference) => {
                s.push_str(&preference.debug(input));
            }
        }
        s
    }
}

pub fn faculty_teaching_days(input: &Input, schedule: &Schedule, faculty: usize, days_to_check: Days) -> Days {
    let days = input.faculty[faculty].sections.iter().fold(0, |days, &section| {
        days | schedule.placements[section].time_slot.map_or(0, |slot| input.time_slots[slot].days.days)
    });
    Days { days: days & days_to_check.days }
}

fn placed_sections_in_half<'a>(
    input: &Input,
    schedule: &Schedule,
    sections: &'a [usize],
    half: Option<SectionBlock>,
) -> Cow<'a, [usize]> {
    match half {
        None => Cow::Borrowed(sections),
        Some(half) => Cow::Owned(
            sections
                .iter()
                .copied()
                .filter(|&section| schedule.is_placed(section) && half.overlaps(input.block(section)))
                .collect(),
        ),
    }
}

fn shared_day_off_satisfied(
    input: &Input,
    schedule: &Schedule,
    faculty: [usize; 2],
    days_to_check: Days,
    half: Option<SectionBlock>,
) -> bool {
    let teaching_days = |member: usize| {
        if half.is_none() {
            return faculty_teaching_days(input, schedule, member, days_to_check);
        }
        let sections = placed_sections_in_half(input, schedule, &input.faculty[member].sections, half);
        let days = sections
            .iter()
            .filter_map(|&section| schedule.placements[section].time_slot)
            .fold(0, |days, slot| days | input.time_slots[slot].days.days);
        Days { days: days & days_to_check.days }
    };
    if let Some(block) = half
        && !faculty.iter().any(|&member| {
            input.faculty[member]
                .sections
                .iter()
                .any(|&section| schedule.is_placed(section) && block.overlaps(input.block(section)))
        })
    {
        return true;
    }
    let [first, second] = faculty.map(teaching_days);
    first.days == second.days && first.len() + 1 == days_to_check.len()
}

impl FacultyPreference {
    pub fn description(&self, input: &Input) -> String {
        let faculty = &input.faculty[self.faculty].name;
        let description = match &self.kind {
            FacultyPreferenceKind::AvoidRooms { section, rooms } => format!(
                "avoid {} for {}",
                rooms.iter().map(|&room| input.rooms[room].name.as_str()).collect::<Vec<_>>().join(", "),
                input.sections[*section].name
            ),
            FacultyPreferenceKind::AvoidTimeSlots { section, time_slots } => format!(
                "avoid {} for {}",
                time_slots
                    .iter()
                    .map(|&time_slot| input.time_slots[time_slot].name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                input.sections[*section].name
            ),
            FacultyPreferenceKind::DaysOff { desired, .. } => {
                format!("have {desired} day{} off", if *desired == 1 { "" } else { "s" })
            }
            FacultyPreferenceKind::SameDayOffAs { other_faculty, .. } => {
                format!("have one day off that matches {}", input.faculty[*other_faculty].name)
            }
            FacultyPreferenceKind::EvenlySpread { .. } => "spread classes evenly across days".to_string(),
            FacultyPreferenceKind::NoRoomSwitch { .. } => "avoid room switches between consecutive classes".to_string(),
            FacultyPreferenceKind::TooManyRooms { desired_max_rooms } => {
                format!("use at most {desired_max_rooms} rooms")
            }
            FacultyPreferenceKind::TooManyRoomsInBlocks { limits: [a, b] } => {
                format!("use at most {a} rooms in A and {b} rooms in B")
            }
            FacultyPreferenceKind::GapTooLong { duration, .. } => format!("avoid gaps longer than {duration}"),
            FacultyPreferenceKind::GapTooShort { duration, .. } => format!("avoid gaps shorter than {duration}"),
            FacultyPreferenceKind::ClusterTooLong { duration, .. } => {
                format!("avoid clusters longer than {duration}")
            }
            FacultyPreferenceKind::ClusterTooShort { duration, .. } => {
                format!("avoid clusters shorter than {duration}")
            }
            FacultyPreferenceKind::TimePatternMatch { sections } => format!(
                "use one time pattern for {}",
                sections.iter().map(|&section| input.sections[section].name.as_str()).collect::<Vec<_>>().join(", ")
            ),
        };
        format!("{faculty} wants to {description}")
    }

    fn debug(&self, input: &Input) -> String {
        format!("{} (stated {}): {}", self.priority, self.stated_priority, self.description(input))
    }

    fn spans_blocks(&self, input: &Input) -> bool {
        match &self.kind {
            FacultyPreferenceKind::AvoidRooms { .. } | FacultyPreferenceKind::AvoidTimeSlots { .. } => false,
            FacultyPreferenceKind::SameDayOffAs { other_faculty, .. } => input.spans_blocks(
                [self.faculty, *other_faculty].iter().flat_map(|&f| input.faculty[f].sections.iter().copied()),
            ),
            FacultyPreferenceKind::TimePatternMatch { sections } => input.spans_blocks(sections.iter().copied()),
            _ => input.spans_blocks(self.sections.iter().copied()),
        }
    }

    pub fn check(&self, input: &Input, schedule: &Schedule) -> Vec<Penalty> {
        if self.spans_blocks(input) {
            for half in SectionBlock::HALVES {
                let mut penalties = self.check_in_half(input, schedule, Some(half));
                if !penalties.is_empty() {
                    penalties.truncate(1);
                    return penalties;
                }
            }
            return Vec::new();
        }
        self.check_in_half(input, schedule, None)
    }

    fn check_in_half(&self, input: &Input, schedule: &Schedule, half: Option<SectionBlock>) -> Vec<Penalty> {
        match &self.kind {
            &FacultyPreferenceKind::SameDayOffAs { other_faculty, days_to_check } => {
                if shared_day_off_satisfied(input, schedule, [self.faculty, other_faculty], days_to_check, half) {
                    Vec::new()
                } else {
                    vec![Penalty::SameDayOffAs { priority: self.priority, faculty: self.faculty, other_faculty }]
                }
            }
            FacultyPreferenceKind::AvoidRooms { section, rooms } => {
                let Some(room) = schedule.placements[*section].room else {
                    return Vec::new();
                };
                if rooms.contains(&room) {
                    vec![Penalty::RoomPreference {
                        priority: self.priority,
                        faculty: Some(self.faculty),
                        section: *section,
                        room,
                    }]
                } else {
                    Vec::new()
                }
            }
            FacultyPreferenceKind::AvoidTimeSlots { section, time_slots } => {
                let Some(time_slot) = schedule.placements[*section].time_slot else {
                    return Vec::new();
                };
                if time_slots.contains(&time_slot) {
                    vec![Penalty::TimeSlotPreference {
                        priority: self.priority,
                        faculty: Some(self.faculty),
                        section: *section,
                        time_slot,
                    }]
                } else {
                    Vec::new()
                }
            }
            FacultyPreferenceKind::TimePatternMatch { sections } => {
                let criterion = Criterion::SectionsWithDifferentTimePatterns {
                    priority: self.priority,
                    sections: sections.clone(),
                };
                criterion
                    .check_in_half(input, schedule, half)
                    .into_iter()
                    .map(|penalty| match penalty {
                        Penalty::SectionsWithDifferentTimePatterns { priority, sections, time_slots, .. } => {
                            Penalty::SectionsWithDifferentTimePatterns {
                                priority,
                                faculty: Some(self.faculty),
                                sections,
                                time_slots,
                            }
                        }
                        _ => unreachable!("time-pattern criterion returned an unrelated penalty"),
                    })
                    .collect()
            }
            kind => {
                let mut days_off = None;
                let mut evenly_spread = None;
                let mut no_room_switch = None;
                let mut too_many_rooms = None;
                let mut days_to_check = Days { days: 0 };
                let mut max_gap_within_cluster = Duration::new(0);
                let mut distribution_intervals = Vec::new();

                match *kind {
                    FacultyPreferenceKind::DaysOff { days_to_check: days, desired } => {
                        days_to_check = days;
                        days_off = Some((self.priority, desired));
                    }
                    FacultyPreferenceKind::EvenlySpread { days_to_check: days } => {
                        days_to_check = days;
                        evenly_spread = Some(self.priority);
                    }
                    FacultyPreferenceKind::NoRoomSwitch { days_to_check: days, max_gap } => {
                        days_to_check = days;
                        max_gap_within_cluster = max_gap;
                        no_room_switch = Some(self.priority);
                    }
                    FacultyPreferenceKind::TooManyRooms { desired_max_rooms } => {
                        too_many_rooms = Some((self.priority, desired_max_rooms));
                    }
                    FacultyPreferenceKind::TooManyRoomsInBlocks { limits: [a, b] } => {
                        too_many_rooms = Some((self.priority, if half == Some(SectionBlock::B) { b } else { a }));
                    }
                    FacultyPreferenceKind::GapTooLong { days_to_check: days, duration, max_gap } => {
                        days_to_check = days;
                        max_gap_within_cluster = max_gap;
                        distribution_intervals
                            .push(DistributionInterval::GapTooLong { priority: self.priority, duration });
                    }
                    FacultyPreferenceKind::GapTooShort { days_to_check: days, duration, max_gap } => {
                        days_to_check = days;
                        max_gap_within_cluster = max_gap;
                        distribution_intervals
                            .push(DistributionInterval::GapTooShort { priority: self.priority, duration });
                    }
                    FacultyPreferenceKind::ClusterTooLong { days_to_check: days, duration, max_gap } => {
                        days_to_check = days;
                        max_gap_within_cluster = max_gap;
                        distribution_intervals
                            .push(DistributionInterval::ClusterTooLong { priority: self.priority, duration });
                    }
                    FacultyPreferenceKind::ClusterTooShort { days_to_check: days, duration, max_gap } => {
                        days_to_check = days;
                        max_gap_within_cluster = max_gap;
                        distribution_intervals
                            .push(DistributionInterval::ClusterTooShort { priority: self.priority, duration });
                    }
                    FacultyPreferenceKind::AvoidRooms { .. }
                    | FacultyPreferenceKind::AvoidTimeSlots { .. }
                    | FacultyPreferenceKind::TimePatternMatch { .. }
                    | FacultyPreferenceKind::SameDayOffAs { .. } => unreachable!(),
                }

                Criterion::FacultyPreference {
                    faculty: self.faculty,
                    sections: self.sections.clone(),
                    days_to_check,
                    days_off,
                    evenly_spread,
                    no_room_switch,
                    too_many_rooms,
                    max_gap_within_cluster,
                    distribution_intervals,
                }
                .check_in_half(input, schedule, half)
            }
        }
    }
}

/// A personal placement may improve curriculum counts and change only the
/// acting faculty member's own penalties. Keep other, unattributed penalties
/// unchanged, including penalties shared by the actor and a colleague.
pub fn check_personal_placement(before: &Schedule, after: &Schedule, actor: usize) -> Result<(), String> {
    let curriculum = |schedule: &Schedule| {
        let mut score = [0usize; PRIORITY_LEVELS];
        score[LEVEL_FOR_UNPLACED_SECTION as usize] =
            usize::try_from(schedule.score.unplaced()).expect("negative unplaced count");
        for penalty in schedule.penalties.iter().flatten() {
            if matches!(
                penalty,
                Penalty::OfferingConflict { .. } | Penalty::SoftConflict { .. } | Penalty::AntiConflict { .. }
            ) {
                score[penalty.get_priority() as usize] += 1;
            }
        }
        score
    };
    let protected = |penalty: &&Penalty| {
        if matches!(
            penalty,
            Penalty::OfferingConflict { .. } | Penalty::SoftConflict { .. } | Penalty::AntiConflict { .. }
        ) {
            return false;
        }
        if let Penalty::SameDayOffAs { faculty, other_faculty, .. } = **penalty {
            return faculty != actor || other_faculty != actor;
        }
        penalty.faculty().as_slice() != [actor]
    };
    let before_curriculum = curriculum(before);
    let after_curriculum = curriculum(after);
    if let Some((priority, (&before, &after))) =
        before_curriculum.iter().zip(&after_curriculum).enumerate().find(|(_, (before, after))| before != after)
        && after > before
    {
        return Err(format!("personal placement would worsen curriculum priority {priority} from {before} to {after}"));
    }
    if before.penalties.len() != after.penalties.len()
        || before
            .penalties
            .iter()
            .zip(&after.penalties)
            .any(|(before, after)| !before.iter().filter(protected).eq(after.iter().filter(protected)))
    {
        return Err(
            "personal placement would change a penalty outside the acting faculty member’s own preferences".into()
        );
    }
    Ok(())
}

impl Penalty {
    pub fn faculty(&self) -> Vec<usize> {
        match *self {
            Penalty::RoomPreference { faculty, .. }
            | Penalty::TimeSlotPreference { faculty, .. }
            | Penalty::SectionsWithDifferentTimePatterns { faculty, .. } => faculty.into_iter().collect(),
            Penalty::ClusterTooShort { faculty, .. }
            | Penalty::ClusterTooLong { faculty, .. }
            | Penalty::GapTooShort { faculty, .. }
            | Penalty::GapTooLong { faculty, .. }
            | Penalty::DaysOff { faculty, .. }
            | Penalty::SameDayOffAs { faculty, .. }
            | Penalty::DaysEvenlySpread { faculty, .. }
            | Penalty::RoomSwitch { faculty, .. }
            | Penalty::RoomCount { faculty, .. } => vec![faculty],
            Penalty::SharedDayOff { faculty, .. } => faculty.to_vec(),
            Penalty::OfferingConflict { .. } | Penalty::SoftConflict { .. } | Penalty::AntiConflict { .. } => {
                Vec::new()
            }
        }
    }

    pub fn get_priority(&self) -> u8 {
        match *self {
            Penalty::OfferingConflict { priority, .. } | Penalty::SoftConflict { priority, .. } => priority,

            Penalty::AntiConflict { priority, .. } => priority,

            Penalty::RoomPreference { priority, .. } => priority,

            Penalty::TimeSlotPreference { priority, .. } => priority,

            Penalty::ClusterTooShort { priority, .. } => priority,

            Penalty::ClusterTooLong { priority, .. } => priority,

            Penalty::GapTooShort { priority, .. } => priority,

            Penalty::GapTooLong { priority, .. } => priority,

            Penalty::DaysOff { priority, .. } => priority,
            Penalty::SameDayOffAs { priority, .. } => priority,
            Penalty::SharedDayOff { priority, .. } => priority,

            Penalty::DaysEvenlySpread { priority, .. } => priority,

            Penalty::RoomSwitch { priority, .. } => priority,

            Penalty::RoomCount { priority, .. } => priority,

            Penalty::SectionsWithDifferentTimePatterns { priority, .. } => priority,
        }
    }

    pub fn get_sections(&self, input: &Input) -> Vec<usize> {
        match self {
            Penalty::OfferingConflict { pairs, .. } => {
                let mut sections: Vec<_> = pairs.iter().flatten().copied().collect();
                sections.sort_unstable();
                sections.dedup();
                sections
            }
            Penalty::SoftConflict { sections, .. } => sections.to_vec(),

            Penalty::AntiConflict { single, group, .. } => {
                let mut lst = group.clone();
                lst.push(*single);
                lst
            }

            &Penalty::RoomPreference { section, .. } => vec![section],

            &Penalty::TimeSlotPreference { section, .. } => vec![section],

            &Penalty::ClusterTooShort { faculty, .. } => input.faculty[faculty].sections.clone(),

            &Penalty::ClusterTooLong { faculty, .. } => input.faculty[faculty].sections.clone(),

            &Penalty::GapTooShort { faculty, .. } => input.faculty[faculty].sections.clone(),

            &Penalty::GapTooLong { faculty, .. } => input.faculty[faculty].sections.clone(),

            &Penalty::DaysOff { faculty, .. } => input.faculty[faculty].sections.clone(),
            &Penalty::SameDayOffAs { faculty, other_faculty, .. } => {
                let mut sections = input.faculty[faculty].sections.clone();
                sections.extend_from_slice(&input.faculty[other_faculty].sections);
                sections.sort_unstable();
                sections.dedup();
                sections
            }
            &Penalty::SharedDayOff { faculty, .. } => {
                let mut sections = input.faculty[faculty[0]].sections.clone();
                sections.extend_from_slice(&input.faculty[faculty[1]].sections);
                sections.sort_unstable();
                sections.dedup();
                sections
            }

            &Penalty::DaysEvenlySpread { faculty, .. } => input.faculty[faculty].sections.clone(),

            Penalty::RoomSwitch { sections, .. } => sections.to_vec(),

            &Penalty::RoomCount { faculty, .. } => input.faculty[faculty].sections.clone(),

            Penalty::SectionsWithDifferentTimePatterns { sections, .. } => sections.to_vec(),
        }
    }

    pub fn get_score_message(&self, input: &Input, schedule: &Schedule) -> (u8, String) {
        match self {
            Penalty::OfferingConflict { priority, pairs } => (
                *priority,
                pairs
                    .iter()
                    .map(|&[a, b]| format!("{} overlaps {}", input.sections[a].name, input.sections[b].name))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            &Penalty::SoftConflict { priority, sections: [a, b] } => {
                let ts_a = schedule.placements[a].time_slot.unwrap();
                let ts_b = schedule.placements[b].time_slot.unwrap();
                if ts_a == ts_b {
                    (
                        priority,
                        format!(
                            "{} and {} both meet at {}",
                            input.sections[a].name, input.sections[b].name, input.time_slots[ts_a].name
                        ),
                    )
                } else {
                    (
                        priority,
                        format!(
                            "{} at {} overlaps {} at {}",
                            input.sections[a].name,
                            input.time_slots[ts_a],
                            input.sections[b].name,
                            input.time_slots[ts_b].name
                        ),
                    )
                }
            }

            Penalty::AntiConflict { priority, single, group } => {
                let mut group_names = String::new();
                let mut sep = "";
                for elt in group {
                    group_names.push_str(sep);
                    sep = " or ";
                    group_names.push_str(&input.sections[*elt].name);
                }
                (*priority, format!("{} should be at the same time as {}", input.sections[*single].name, group_names))
            }

            &Penalty::RoomPreference { priority, faculty: Some(faculty), section, room } => (
                priority,
                format!(
                    "{} is assigned to teach {} in {}",
                    input.faculty[faculty].name, input.sections[section].name, input.rooms[room].name
                ),
            ),

            &Penalty::RoomPreference { priority, faculty: None, section, room } => match input.sections[section]
                .faculty
                .len()
            {
                0 => (priority, format!("{} is assigned to {}", input.sections[section].name, input.rooms[room].name)),
                1 => (
                    priority,
                    format!(
                        "{} is assigned to teach {} in {}",
                        input.faculty[input.sections[section].faculty[0]].name,
                        input.sections[section].name,
                        input.rooms[room].name
                    ),
                ),
                _ => {
                    let mut names = String::new();
                    let mut sep = "";
                    for &faculty in &input.sections[section].faculty {
                        write!(&mut names, "{}{}", sep, input.faculty[faculty].name).unwrap();
                        sep = " and ";
                    }
                    (
                        priority,
                        format!(
                            "{} are assigned to teach {} in {}",
                            names, input.sections[section].name, input.rooms[room].name
                        ),
                    )
                }
            },

            &Penalty::TimeSlotPreference { priority, faculty: Some(faculty), section, time_slot } => (
                priority,
                format!(
                    "{} is scheduled to teach {} at {}",
                    input.faculty[faculty].name, input.sections[section].name, input.time_slots[time_slot].name
                ),
            ),

            &Penalty::TimeSlotPreference { priority, faculty: None, section, time_slot } => {
                match input.sections[section].faculty.len() {
                    0 => (
                        priority,
                        format!(
                            "{} is scheduled at {}",
                            input.sections[section].name, input.time_slots[time_slot].name
                        ),
                    ),
                    1 => (
                        priority,
                        format!(
                            "{} is scheduled to teach {} at {}",
                            input.faculty[input.sections[section].faculty[0]].name,
                            input.sections[section].name,
                            input.time_slots[time_slot].name
                        ),
                    ),
                    _ => {
                        let mut names = String::new();
                        let mut sep = "";
                        for &faculty in &input.sections[section].faculty {
                            write!(&mut names, "{}{}", sep, input.faculty[faculty].name).unwrap();
                            sep = " and ";
                        }
                        (
                            priority,
                            format!(
                                "{} are scheduled to teach {} at {}",
                                names, input.sections[section].name, input.time_slots[time_slot].name
                            ),
                        )
                    }
                }
            }

            &Penalty::ClusterTooShort { priority, faculty, duration } => (
                priority,
                format!("{} has a cluster of classes that is only {} long", input.faculty[faculty].name, duration,),
            ),

            &Penalty::ClusterTooLong { priority, faculty, duration } => (
                priority,
                format!("{} has a run of back-to-back classes that lasts {}", input.faculty[faculty].name, duration,),
            ),

            &Penalty::GapTooShort { priority, faculty, duration } => (
                priority,
                format!(
                    "{} has a break between clusters of classes that is only {} long",
                    input.faculty[faculty].name, duration,
                ),
            ),

            &Penalty::GapTooLong { priority, faculty, duration } => (
                priority,
                format!("{} has to wait {} between clusters of classes", input.faculty[faculty].name, duration,),
            ),

            &Penalty::SameDayOffAs { priority, faculty, other_faculty } => (
                priority,
                format!(
                    "{} wants one day off that matches {}, but do not get it",
                    input.faculty[faculty].name, input.faculty[other_faculty].name
                ),
            ),
            &Penalty::SharedDayOff { priority, faculty } => (
                priority,
                format!(
                    "{} and {} want one matching day off, but do not get it",
                    input.faculty[faculty[0]].name, input.faculty[faculty[1]].name
                ),
            ),
            &Penalty::DaysOff { priority, faculty, desired, actual: _actual } => (
                priority,
                if desired == 0 {
                    format!("{} has a day off but does not want one", input.faculty[faculty].name)
                } else {
                    format!("{} wants a day off but did not get one", input.faculty[faculty].name)
                },
            ),

            &Penalty::DaysEvenlySpread { priority, faculty } => {
                (priority, format!("{} has more classes some days than others", input.faculty[faculty].name))
            }

            &Penalty::RoomSwitch { priority, faculty, sections: [section_a, section_b], rooms: [room_a, room_b] } => (
                priority,
                format!(
                    "{} has {} and {} back-to-back and has to move from {} to {}",
                    input.faculty[faculty].name,
                    input.sections[section_a].name,
                    input.sections[section_b].name,
                    input.rooms[room_a].name,
                    input.rooms[room_b].name,
                ),
            ),

            &Penalty::RoomCount { priority, faculty, desired, actual } => (
                priority,
                format!(
                    "{}'s classes are spread across {} room{} instead of being packed into {}",
                    input.faculty[faculty].name,
                    actual,
                    if actual == 1 { "" } else { "s" },
                    desired
                ),
            ),

            Penalty::SectionsWithDifferentTimePatterns { priority, faculty: owner, sections, time_slots } => {
                (*priority, {
                    let mut faculty = owner.map_or_else(Vec::new, |faculty| vec![faculty]);
                    if faculty.is_empty() {
                        for &section in sections {
                            faculty.extend_from_slice(&input.sections[section].faculty);
                        }
                        faculty.sort();
                        faculty.dedup();
                    }

                    let first_section = &input.sections[sections[0]].name;
                    let first_time_slot = &input.time_slots[time_slots[0]].name;
                    let sections = &sections[1..];
                    let time_slots = &time_slots[1..];

                    let mut s = match faculty.len() {
                        0 => format!("{} is scheduled at {}", first_section, first_time_slot),
                        1 => format!(
                            "{} is scheduled to teach {} at {}",
                            input.faculty[faculty[0]].name, first_section, first_time_slot
                        ),
                        _ => {
                            let mut names = String::new();
                            let mut sep = "";
                            for &i in &faculty {
                                write!(&mut names, "{}{}", sep, input.faculty[i].name).unwrap();
                                sep = " and ";
                            }
                            format!("{} are scheduled to teach {} at {}", names, first_section, first_time_slot)
                        }
                    };

                    for (section, time_slot) in std::iter::zip(sections, time_slots) {
                        write!(
                            &mut s,
                            " and {} at {}",
                            input.sections[*section].name, input.time_slots[*time_slot].name
                        )
                        .unwrap();
                    }
                    write!(&mut s, " but they have different time patterns").unwrap();
                    s
                })
            }
        }
    }
}

#[cfg(test)]
mod personal_placement_tests {
    use super::*;

    fn schedule(penalties: Vec<Penalty>) -> Schedule {
        let mut score = Score::new();
        for penalty in &penalties {
            score += penalty.get_priority();
        }
        Schedule {
            placements: vec![],
            room_placements: vec![],
            penalties: vec![penalties],
            score,
            optimum_score_prefix: vec![],
        }
    }

    #[test]
    fn personal_moves_reject_equal_count_penalty_transfers() {
        let assigned_penalty =
            |faculty| Penalty::TimeSlotPreference { priority: 10, faculty: Some(faculty), section: 0, time_slot: 1 };
        let before = schedule(vec![assigned_penalty(1)]);
        let after = schedule(vec![assigned_penalty(2)]);
        assert_eq!(before.score.levels, after.score.levels);
        assert!(check_personal_placement(&before, &after, 0).unwrap_err().contains("outside the acting faculty"));
    }

    #[test]
    fn personal_moves_allow_own_changes_and_curriculum_improvement_only() {
        let curriculum = Penalty::SoftConflict { priority: 2, sections: [0, 1] };
        let own = Penalty::DaysOff { priority: 10, faculty: 0, desired: 1, actual: 0 };
        let peer = Penalty::DaysOff { priority: 10, faculty: 1, desired: 2, actual: 0 };
        let joint = Penalty::SharedDayOff { priority: 11, faculty: [0, 1] };
        let before = schedule(vec![curriculum.clone(), peer.clone()]);
        let improved = schedule(vec![own.clone(), peer.clone()]);
        assert!(check_personal_placement(&before, &improved, 0).is_ok());
        assert!(check_personal_placement(&improved, &before, 0).unwrap_err().contains("curriculum priority 2"));
        let shifted_peer = schedule(vec![Penalty::DaysOff { priority: 10, faculty: 1, desired: 2, actual: 1 }]);
        assert!(
            check_personal_placement(&before, &shifted_peer, 0).unwrap_err().contains("outside the acting faculty")
        );
        assert!(check_personal_placement(&schedule(vec![joint]), &schedule(vec![own]), 0).is_err());
    }
}
