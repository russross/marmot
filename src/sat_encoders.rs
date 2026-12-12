#![allow(clippy::too_many_arguments)]
#![allow(clippy::collapsible_if)]

use super::cnf::Encoding;
use super::error::{Result, err};
use super::input::*;
use super::sat_criteria::*;
use super::score::{Criterion, DistributionInterval, IntervalKind};
use crate::sat_solver::PlacementPins;
use crate::solver::Schedule;
use itertools::Itertools;
use std::collections::{BTreeSet, HashMap, HashSet, hash_map::Entry};

// Encode a single criterion into the SAT instance
pub fn encode_criterion(input: &Input, encoding: &mut Encoding, criterion: &SatCriterion) -> Result<()> {
    encode_with_pins(input, encoding, criterion, &PlacementPins::new())
}

pub(super) fn encode_with_pins(
    input: &Input,
    encoding: &mut Encoding,
    criterion: &SatCriterion,
    pins: &PlacementPins,
) -> Result<()> {
    match criterion {
        SatCriterion::BlockPreference { criterion, priority } => {
            encode_block_preference(input, encoding, *criterion, *priority, pins);
            Ok(())
        }
        SatCriterion::Conflict { sections, priority } => encode_conflict(input, encoding, *priority, *sections, pins),

        SatCriterion::AntiConflict { single, group, priority } => {
            encode_anti_conflict(input, encoding, *priority, *single, group)
        }

        SatCriterion::RoomPreference { section, room, priority } => {
            encode_room_preference(input, encoding, *priority, *section, *room)
        }

        SatCriterion::TimeSlotPreference { section, time_slot, priority } => {
            encode_time_slot_preference(input, encoding, *priority, *section, *time_slot)
        }

        SatCriterion::FacultyDaysOff { faculty, days_to_check, desired_days_off, priority } => {
            encode_faculty_days_off(input, encoding, *priority, *faculty, *days_to_check, *desired_days_off, pins)
        }
        SatCriterion::FacultySameDayOff { faculty, days_to_check, priority } => {
            encode_faculty_same_day_off(input, encoding, *priority, *faculty, *days_to_check, pins)
        }

        SatCriterion::FacultyEvenlySpread { faculty, days_to_check, priority } => {
            encode_faculty_evenly_spread(input, encoding, *priority, *faculty, *days_to_check, pins)
        }

        SatCriterion::FacultyNoRoomSwitch { faculty, days_to_check, max_gap_within_cluster, priority } => {
            encode_faculty_no_room_switch(input, encoding, *priority, *faculty, *days_to_check, *max_gap_within_cluster)
        }

        SatCriterion::FacultyTooManyRooms { faculty, desired_max_rooms, priority } => {
            encode_faculty_too_many_rooms(input, encoding, *priority, *faculty, *desired_max_rooms)
        }

        SatCriterion::FacultyClusterTooShort { faculty, days_to_check, duration, max_gap_within_cluster, priority } => {
            encode_faculty_cluster_too_short(
                input,
                encoding,
                *priority,
                *faculty,
                *days_to_check,
                *duration,
                *max_gap_within_cluster,
                pins,
            )
        }

        SatCriterion::FacultyIntervals {
            faculty,
            days_to_check,
            direction,
            bounds,
            max_gap_within_cluster,
            priority,
        } => {
            if bounds.iter().any(|bound| matches!(bound,
                DistributionInterval::GapTooShort { duration, .. } | DistributionInterval::GapTooLong { duration, .. } | DistributionInterval::ClusterTooLong { duration, .. } if duration.minutes == 0)) {
                return err("interval bounds must be positive");
            }
            encode_faculty_cluster_helper(
                input,
                encoding,
                *faculty,
                *days_to_check,
                *max_gap_within_cluster,
                *priority,
                pins,
                |clusters, _day| match direction {
                    IntervalKind::LongCluster => clusters
                        .iter()
                        .filter(|&&(start, end)| direction.priority(bounds, end - start) == Some(*priority))
                        .count(),
                    IntervalKind::ShortGap | IntervalKind::LongGap => clusters
                        .windows(2)
                        .filter(|pair| direction.priority(bounds, pair[1].0 - pair[0].1) == Some(*priority))
                        .count(),
                },
                |n, day| {
                    let label = match direction {
                        IntervalKind::LongCluster => "long teaching cluster",
                        IntervalKind::ShortGap => "short gap",
                        IntervalKind::LongGap => "long gap",
                    };
                    format!("has {label} #{n} on {}", Days { days: 1 << day })
                },
            )
        }

        SatCriterion::TimePatternMatch { sections, priority } => {
            encode_time_pattern_match(input, encoding, *priority, sections)
        }
    }
}

// Encode only the mixed-block slow path from the shared scorer. Enumerate
// each half independently, so choices in one half never multiply those in
// the other. A single hallpass covers both sets of violating assignments.
pub(super) fn encode_block_preference(
    input: &Input,
    encoding: &mut Encoding,
    criterion: usize,
    priority: u8,
    pins: &PlacementPins,
) {
    let rule = &input.criteria[criterion];
    let start = encoding.clauses.len();
    let mut enumerator = BlockPreferenceEncoder {
        input,
        encoding,
        rule,
        priority,
        schedule: Schedule::new(input),
        half: SectionBlock::A,
        sections: Vec::new(),
        clause: Vec::new(),
        hallpass: None,
        accepted: false,
        uses_rooms: rule.preference_uses_rooms(),
    };
    let sections = rule.get_culpable_sections();
    for half in SectionBlock::HALVES {
        enumerator.half = half;
        enumerator.sections = sections
            .iter()
            .copied()
            .filter(|&section| half.overlaps(input.block(section)) && !input.sections[section].time_slots.is_empty())
            .collect();
        enumerator.accepted = false;
        let before = enumerator.encoding.clauses.len();
        enumerator.enumerate(0, pins);
        if !enumerator.accepted && enumerator.encoding.clauses.len() > before {
            enumerator.encoding.clauses.truncate(start);
            enumerator.encoding.add_clause(vec![enumerator.hallpass.unwrap()]);
            break;
        }
    }
}

struct BlockPreferenceEncoder<'a> {
    input: &'a Input,
    encoding: &'a mut Encoding,
    rule: &'a Criterion,
    priority: u8,
    schedule: Schedule,
    half: SectionBlock,
    sections: Vec<usize>,
    clause: Vec<i32>,
    uses_rooms: bool,
    accepted: bool,
    hallpass: Option<i32>,
}

impl BlockPreferenceEncoder<'_> {
    fn enumerate(&mut self, next: usize, pins: &PlacementPins) {
        let Some(&section) = self.sections.get(next) else {
            if self
                .rule
                .check_in_half(self.input, &self.schedule, Some(self.half))
                .iter()
                .any(|penalty| penalty.get_priority() == self.priority)
            {
                let penalty = *self.hallpass.get_or_insert_with(|| {
                    self.encoding.new_hallpass(
                        self.priority,
                        format!("{} in either half of the term", self.rule.debug(self.input)),
                    )
                });
                self.clause.push(penalty);
                self.encoding.add_clause(self.clause.clone());
                self.clause.pop();
            } else {
                self.accepted = true;
            }
            return;
        };
        if let Some(&(time_slot, room)) = pins.get(&section) {
            self.schedule.placements[section].time_slot = time_slot;
            self.schedule.placements[section].room = room;
            self.enumerate(next + 1, pins);
        } else {
            let activity = &self.input.sections[section];
            for option in &activity.time_slots {
                self.schedule.placements[section].time_slot = Some(option.time_slot);
                self.clause.push(-self.encoding.section_time_vars[&(section, option.time_slot)]);
                if self.uses_rooms && !activity.rooms.is_empty() {
                    for option in &activity.rooms {
                        self.schedule.placements[section].room = Some(option.room);
                        self.clause.push(-self.encoding.section_room_vars[&(section, option.room)]);
                        self.enumerate(next + 1, pins);
                        self.clause.pop();
                    }
                } else {
                    self.enumerate(next + 1, pins);
                }
                self.clause.pop();
            }
        }
        self.schedule.placements[section].time_slot = None;
        self.schedule.placements[section].room = None;
    }
}

// Encode a conflict constraint
//
// A conflict specifies that two sections cannot be scheduled at conflicting times.
// This function creates a hallpass variable and adds clauses to enforce that if
// both sections are scheduled at conflicting times, the hallpass variable must be
// true (indicating a violation that is allowed).
fn encode_conflict(
    input: &Input,
    encoding: &mut Encoding,
    priority: u8,
    [a, b]: [usize; 2],
    pins: &PlacementPins,
) -> Result<()> {
    if a == b || a >= input.sections.len() || b >= input.sections.len() {
        return err(format!("Invalid conflict between sections {a} and {b}"));
    }
    let left = slot_choices(input, pins, a);
    let right = slot_choices(input, pins, b);
    let mut conflicts = Vec::new();
    for &x in left.iter().flatten() {
        for &y in right.iter().flatten() {
            if input.meetings_overlap(a, x, b, y) {
                conflicts.push((x, y));
            }
        }
    }
    if conflicts.is_empty() {
        return Ok(());
    }
    let hallpass =
        encoding.new_hallpass(priority, format!("{} and {} conflict", input.sections[a].name, input.sections[b].name));
    if conflicts.len() == left.len() * right.len() {
        encoding.add_clause(vec![hallpass]);
    } else {
        for (x, y) in conflicts {
            let first = encoding.section_time_vars.get(&(a, x)).ok_or("missing first conflict slot")?;
            let second = encoding.section_time_vars.get(&(b, y)).ok_or("missing second conflict slot")?;
            encoding.add_clause(vec![-first, -second, hallpass]);
        }
    }
    Ok(())
}

// Encode an anti-conflict constraint
//
// An anti-conflict specifies that a single section must be scheduled at the same time
// as at least one section from a specified group. This function creates a hallpass
// variable and adds clauses to enforce that if the single section is scheduled at a
// time when no group section is scheduled, the hallpass variable must be true
// (indicating a violation that is allowed).
fn encode_anti_conflict(
    input: &Input,
    encoding: &mut Encoding,
    priority: u8,
    single: usize,
    group: &[usize],
) -> Result<()> {
    let Some(source) = input.sections.get(single) else {
        return err(format!("Single section index {single} in anti-conflict not found"));
    };
    if let Some(section) = group.iter().find(|&&section| section >= input.sections.len()) {
        return err(format!("Group section index {section} in anti-conflict not found"));
    }

    if group.iter().all(|&section| input.block(single).overlaps(input.block(section))) {
        return encode_weekly_anti_conflict(input, encoding, priority, single, group);
    }

    let group_slots: Vec<_> = group
        .iter()
        .copied()
        .filter(|&section| input.block(single).overlaps(input.block(section)))
        .flat_map(|section| input.sections[section].time_slots.iter().map(move |slot| (section, slot.time_slot)))
        .collect();
    if source.time_slots.is_empty() || group_slots.is_empty() {
        return Ok(());
    }
    let hallpass =
        encoding.new_hallpass(priority, format!("{} should meet at the same time as a group member", source.name));
    let group_placed = encoding.new_var();
    for key in &group_slots {
        let member = encoding.section_time_vars[key];
        encoding.add_clause(vec![-member, group_placed]);
    }
    for slot in &source.time_slots {
        let single_var = encoding.section_time_vars[&(single, slot.time_slot)];
        let mut clause = vec![-single_var, -group_placed, hallpass];
        clause.extend(
            group_slots.iter().filter(|&&(_, time)| time == slot.time_slot).map(|key| encoding.section_time_vars[key]),
        );
        encoding.add_clause(clause);
    }

    Ok(())
}

fn encode_weekly_anti_conflict(
    input: &Input,
    encoding: &mut Encoding,
    priority: u8,
    single: usize,
    group: &[usize],
) -> Result<()> {
    // Format the group sections for the problem message
    let mut group_names = String::new();
    let mut sep = "";
    for &section in group {
        if section >= input.sections.len() {
            return err(format!("Group section index {} in anti-conflict not found", section));
        }
        group_names.push_str(sep);
        group_names.push_str(&input.sections[section].name);
        sep = " or ";
    }

    // Add the problem to the encoding
    let single_name = &input.sections[single].name;
    let hallpass =
        encoding.new_hallpass(priority, format!("{} should be at the same time as {}", single_name, group_names));

    // Verify sections exist
    if single >= input.sections.len() {
        return err(format!("Single section index {} in anti-conflict not found", single));
    }

    if input.sections[single].time_slots.is_empty() {
        return err(format!("Single section {} has no available time slots", input.sections[single].name));
    }

    if group.is_empty() {
        return err(format!("Anti-conflict for {} does not have any group sections", input.sections[single].name));
    }

    // Verify at least one group section shares a time slot with the single section
    let mut has_shared_time_slot = false;
    for &TimeSlotWithOptionalPriority { time_slot: single_time, .. } in &input.sections[single].time_slots {
        for &group_section in group {
            if input.sections[group_section].time_slots.iter().any(|ts| ts.time_slot == single_time) {
                has_shared_time_slot = true;
                break;
            }
        }
        if has_shared_time_slot {
            break;
        }
    }

    if !has_shared_time_slot {
        return err(format!(
            "Anti-conflict for section {} has no shared time slots with any group section",
            input.sections[single].name
        ));
    }

    // For each time slot of the single section
    for &TimeSlotWithOptionalPriority { time_slot: single_time, .. } in &input.sections[single].time_slots {
        // The variable must exist if we've initialized correctly
        if !encoding.section_time_vars.contains_key(&(single, single_time)) {
            return err(format!("Missing variable for section {}, time slot {}", single, single_time));
        }
        let single_var = encoding.section_time_vars[&(single, single_time)];

        // Find group sections that share this exact time slot
        let mut group_vars = Vec::new();
        for &group_section in group {
            if input.sections[group_section].time_slots.iter().any(|ts| ts.time_slot == single_time) {
                // This variable must exist if we've initialized correctly
                if !encoding.section_time_vars.contains_key(&(group_section, single_time)) {
                    return err(format!("Missing variable for section {}, time slot {}", group_section, single_time));
                }
                group_vars.push(encoding.section_time_vars[&(group_section, single_time)]);
            }
        }

        // If no group sections share this time slot
        if group_vars.is_empty() {
            // Encode: single_time_var -> hallpass
            // Equivalent to: (!single_time_var | hallpass)
            encoding.add_clause(vec![-single_var, hallpass]);
        } else {
            // There are some group sections that share this time slot
            // Encode: single_time_var -> (group_var_1 | group_var_2 | ... | hallpass)
            // Equivalent to: (!single_time_var | group_var_1 | group_var_2 | ... | hallpass)
            let mut clause = vec![-single_var];
            clause.extend(group_vars);
            clause.push(hallpass);
            encoding.add_clause(clause);
        }
    }

    Ok(())
}

// Encode a time slot preference constraint
//
// A time slot preference specifies that a section should avoid a specific time slot
// if possible. This function creates a hallpass variable and adds clauses to
// enforce that if the section is assigned to the time slot it should avoid,
// the hallpass variable must be true (indicating a violation that is allowed).
fn encode_time_slot_preference(
    input: &Input,
    encoding: &mut Encoding,
    priority: u8,
    section: usize,
    time_slot: usize,
) -> Result<()> {
    // Add the problem to the encoding
    let section_name = &input.sections[section].name;
    let time_slot_name = &input.time_slots[time_slot].name;
    let hallpass = encoding.new_hallpass(priority, format!("{} should not be at {}", section_name, time_slot_name));

    // Verify section and time slot exist
    if section >= input.sections.len() {
        return err(format!("Section index {} in time preference not found", section));
    }
    if time_slot >= input.time_slots.len() {
        return err(format!("Time slot index {} in time preference not found", time_slot));
    }

    // Verify section could be assigned this time slot
    if !input.sections[section].time_slots.iter().any(|ts| ts.time_slot == time_slot) {
        return err(format!(
            "Time slot {} is not available for section {}",
            input.time_slots[time_slot].name, input.sections[section].name
        ));
    }

    // The section-time variable must exist if we've initialized correctly
    if !encoding.section_time_vars.contains_key(&(section, time_slot)) {
        return err(format!("Missing variable for section {}, time slot {}", section, time_slot));
    }

    let time_var = encoding.section_time_vars[&(section, time_slot)];

    // Encode: time_var -> hallpass
    // Equivalent to: (!time_var OR hallpass)
    encoding.add_clause(vec![-time_var, hallpass]);

    Ok(())
}

// Encode a room preference constraint
//
// A room preference specifies that a section should avoid a specific room
// if possible. This function creates a hallpass variable and adds clauses to
// enforce that if the section is assigned to the room it should avoid,
// the hallpass variable must be true (indicating a violation that is allowed).
fn encode_room_preference(
    input: &Input,
    encoding: &mut Encoding,
    priority: u8,
    section: usize,
    room: usize,
) -> Result<()> {
    // Add the problem to the encoding
    let section_name = &input.sections[section].name;
    let room_name = &input.rooms[room].name;
    let hallpass = encoding.new_hallpass(priority, format!("{} should not be in {}", section_name, room_name));

    // Verify section and room exist
    if section >= input.sections.len() {
        return err(format!("Section index {} in room preference not found", section));
    }
    if room >= input.rooms.len() {
        return err(format!("Room index {} in room preference not found", room));
    }

    // Verify section could be assigned this room
    if !input.sections[section].rooms.iter().any(|r| r.room == room) {
        return err(format!(
            "Room {} is not available for section {}",
            input.rooms[room].name, input.sections[section].name
        ));
    }

    // The section-room variable must exist if we've initialized correctly
    if !encoding.section_room_vars.contains_key(&(section, room)) {
        return err(format!("Missing variable for section {}, room {}", section, room));
    }

    let room_var = encoding.section_room_vars[&(section, room)];

    // Encode: room_var -> hallpass
    // Equivalent to: (!room_var OR hallpass)
    encoding.add_clause(vec![-room_var, hallpass]);

    Ok(())
}

// A time pattern is defined by the number of days and the duration
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Pattern {
    days_count: usize,
    duration: Duration,
}

// Create pattern variables representing "at least one section uses this pattern"
//
// For each distinct time pattern found across all sections, creates a variable that
// will be true if and only if at least one of the specified sections is assigned
// to a time slot with that pattern. Adds clauses connecting section-time variables
// to pattern variables.
fn make_section_pattern_vars(
    input: &Input,
    encoding: &mut Encoding,
    sections: &[usize],
) -> Result<HashMap<Pattern, i32>> {
    // Maps patterns to their variables
    let mut pattern_to_var: HashMap<Pattern, i32> = HashMap::new();

    // Maps patterns to all section time variables with that pattern
    let mut pattern_to_time_vars: HashMap<Pattern, Vec<i32>> = HashMap::new();

    // Scan all sections and their time slots
    for &section in sections {
        if section >= input.sections.len() {
            return err(format!("Section index {} not found", section));
        }

        for &TimeSlotWithOptionalPriority { time_slot, .. } in &input.sections[section].time_slots {
            // Verify the section-time slot variable exists
            if !encoding.section_time_vars.contains_key(&(section, time_slot)) {
                return err(format!("Missing variable for section {}, time slot {}", section, time_slot));
            }

            let time_slot_data = &input.time_slots[time_slot];
            let pattern = Pattern { days_count: time_slot_data.days.len(), duration: time_slot_data.duration };

            // Get or create a variable for this pattern
            if let Entry::Vacant(e) = pattern_to_var.entry(pattern) {
                let var = encoding.new_var();
                e.insert(var);
                pattern_to_time_vars.insert(pattern, Vec::new());
            }

            // Add this section-time variable to the pattern's list
            let time_var = encoding.section_time_vars[&(section, time_slot)];
            pattern_to_time_vars.get_mut(&pattern).unwrap().push(time_var);
        }
    }

    // Add clauses connecting time slot variables to pattern variables
    for (pattern, &pattern_var) in &pattern_to_var {
        let time_vars = &pattern_to_time_vars[pattern];

        // For each section-time variable with this pattern:
        // time_var → pattern_var
        // Equivalent to: !time_var OR pattern_var
        for &time_var in time_vars {
            encoding.add_clause(vec![-time_var, pattern_var]);
        }

        // pattern_var → (time_var_1 OR time_var_2 OR ...)
        // Equivalent to: !pattern_var OR time_var_1 OR time_var_2 OR ...
        if !time_vars.is_empty() {
            let mut clause = vec![-pattern_var];
            clause.extend_from_slice(time_vars);
            encoding.add_clause(clause);
        }
    }

    Ok(pattern_to_var)
}

// Encode a time pattern match constraint
//
// A time pattern match constraint specifies that all sections in a group should
// have the same time pattern (number of days per week, duration). This function
// creates a hallpass variable and adds clauses to enforce that if sections in the
// constraint group are assigned different time patterns, the hallpass variable must
// be true (indicating a violation that is allowed).
fn encode_time_pattern_match(input: &Input, encoding: &mut Encoding, priority: u8, sections: &[usize]) -> Result<()> {
    if sections.len() < 2 {
        return Ok(());
    }

    // Format section names for the problem message
    let mut section_names = String::new();
    let mut sep = "";
    for &section in sections {
        if section >= input.sections.len() {
            return err(format!("Section index {} in time pattern match not found", section));
        }
        section_names.push_str(sep);
        section_names.push_str(&input.sections[section].name);
        sep = " and ";
    }

    let patterns = sections.iter().flat_map(|&s| &input.sections[s].time_slots).map(|option| {
        let t = &input.time_slots[option.time_slot];
        (t.days.len(), t.duration)
    });
    if patterns.unique().take(2).count() < 2 {
        return Ok(());
    }
    let hallpass = encoding.new_hallpass(priority, format!("{} should have the same time pattern", section_names));
    let pattern_to_var = make_section_pattern_vars(input, encoding, sections)?;

    // Get the list of pattern variables
    let pattern_vars: Vec<i32> = pattern_to_var.values().copied().collect();

    // Pinned absences can leave the whole group empty.
    // Ensure at most one pattern is used (or hallpass is true)
    for i in 0..pattern_vars.len() {
        for j in (i + 1)..pattern_vars.len() {
            // Can't have both pattern i and pattern j without hallpass
            // !pattern_i OR !pattern_j OR hallpass
            encoding.add_clause(vec![-pattern_vars[i], -pattern_vars[j], hallpass]);
        }
    }

    Ok(())
}

// Generate links only when a choice can change the count. A fixed
// violation still costs one unit at its original priority.
fn encode_table<T, Links>(
    encoding: &mut Encoding,
    priority: u8,
    rows: Vec<(T, usize)>,
    describe: impl Fn(usize) -> String,
    make_links: impl FnOnce(&mut Encoding) -> Result<Links>,
    forbid: impl Fn(&Links, &T) -> Vec<i32>,
) -> Result<()> {
    let Some(min) = rows.iter().map(|r| r.1).min() else { return Ok(()) };
    let max = rows.iter().map(|r| r.1).max().unwrap();
    let penalties: Vec<_> = (1..=max).map(|n| encoding.new_hallpass(priority, describe(n))).collect();
    for &penalty in &penalties[..min] {
        encoding.add_clause(vec![penalty]);
    }
    if min == max {
        return Ok(());
    }
    let links = make_links(encoding)?;
    for (pattern, count) in rows {
        if count == min {
            continue;
        }
        let mut clause = forbid(&links, &pattern);
        for &penalty in &penalties[min..count] {
            clause.push(penalty);
            encoding.add_clause(clause.clone());
            clause.pop();
        }
    }
    Ok(())
}

fn slot_choices(input: &Input, pins: &PlacementPins, section: usize) -> Vec<Option<usize>> {
    if let Some(&(slot, _)) = pins.get(&section) {
        return vec![slot];
    }
    let options = &input.sections[section].time_slots;
    if options.is_empty() {
        return vec![None];
    }
    options.iter().map(|option| Some(option.time_slot)).collect()
}

// At most 128 distinct unions. Include choices outside the checked days
// and pinned absences, both of which contribute an empty mask.
fn day_masks(input: &Input, pins: &PlacementPins, faculty: usize, days: Days) -> BTreeSet<u8> {
    let mut masks = BTreeSet::from([0]);
    for &section in &input.faculty[faculty].sections {
        let choices: BTreeSet<_> = slot_choices(input, pins, section)
            .into_iter()
            .map(|slot| slot.map_or(0, |t| input.time_slots[t].days.days & days.days))
            .collect();
        masks = masks.iter().flat_map(|&m| choices.iter().map(move |&c| m | c)).collect();
    }
    masks
}

fn forbid_days(vars: &HashMap<u8, i32>, mask: u8) -> Vec<i32> {
    vars.iter().map(|(&day, &var)| if mask & (1 << day) == 0 { var } else { -var }).collect()
}

fn encode_faculty_same_day_off(
    input: &Input,
    encoding: &mut Encoding,
    priority: u8,
    faculty: [usize; 2],
    days: Days,
    pins: &PlacementPins,
) -> Result<()> {
    if faculty[0] == faculty[1] || faculty.iter().any(|&f| f >= input.faculty.len()) {
        return err("invalid shared day off faculty");
    }
    let [first, second] = faculty.map(|f| day_masks(input, pins, f, days));
    let mut rows = Vec::new();
    for a in first {
        for &b in &second {
            rows.push(((a, b), usize::from(a != b || a.count_ones() as usize + 1 != days.len())));
        }
    }
    encode_table(
        encoding,
        priority,
        rows,
        |_| {
            format!(
                "{} wants exactly one representative day off, the same as {}",
                input.faculty[faculty[0]].name, input.faculty[faculty[1]].name
            )
        },
        |e| {
            Ok((
                make_faculty_day_vars(input, e, faculty[0], &days)?,
                make_faculty_day_vars(input, e, faculty[1], &days)?,
            ))
        },
        |(first, second), &(a, b)| {
            let mut clause = forbid_days(first, a);
            clause.extend(forbid_days(second, b));
            clause
        },
    )
}

fn encode_faculty_days_off(
    input: &Input,
    encoding: &mut Encoding,
    priority: u8,
    faculty: usize,
    days: Days,
    desired: usize,
    pins: &PlacementPins,
) -> Result<()> {
    let owner = input.faculty.get(faculty).ok_or("invalid days off faculty")?;
    let rows = day_masks(input, pins, faculty, days)
        .into_iter()
        .map(|mask| (mask, usize::from(days.len() - mask.count_ones() as usize != desired)))
        .collect();
    encode_table(
        encoding,
        priority,
        rows,
        |_| format!("{} wants {} days off", owner.name, desired),
        |e| make_faculty_day_vars(input, e, faculty, &days),
        |links, &mask| forbid_days(links, mask),
    )
}

// Create variables that represent whether a faculty member teaches on specific days.
//
// Variables and their links are shared by all criteria in this encoding. Each
// variable is true if and only if a faculty section is scheduled on that day.
fn make_faculty_day_vars(
    input: &Input,
    encoding: &mut Encoding,
    faculty: usize,
    days_to_check: &Days,
) -> Result<HashMap<u8, i32>> {
    let mut day_to_var = HashMap::new();
    for day in days_to_check.into_iter() {
        if let Some(&var) = encoding.faculty_day_vars.get(&(faculty, day)) {
            day_to_var.insert(day, var);
            continue;
        }
        let mut section_time_vars = Vec::new();
        for &section in &input.faculty[faculty].sections {
            for option in &input.sections[section].time_slots {
                if input.time_slots[option.time_slot].days.contains(day) {
                    let &var = encoding.section_time_vars.get(&(section, option.time_slot)).ok_or_else(|| {
                        format!("Missing variable for section {}, time slot {}", section, option.time_slot)
                    })?;
                    section_time_vars.push(var);
                }
            }
        }
        let day_var = encoding.new_var();
        let mut clause = vec![-day_var];
        clause.extend_from_slice(&section_time_vars);
        encoding.add_clause(clause);
        for time_var in section_time_vars {
            encoding.add_clause(vec![-time_var, day_var]);
        }
        encoding.faculty_day_vars.insert((faculty, day), day_var);
        day_to_var.insert(day, day_var);
    }

    Ok(day_to_var)
}

// Helper functions for faculty time cluster constraints

// Create variables that represent when a faculty member is scheduled in specific time slots.
//
// Creates variables for each unique time slot that could be assigned to any of the faculty member's
// sections, but only for time slots that meet on at least one of the days in days_to_check.
pub fn make_faculty_time_slot_vars(
    input: &Input,
    encoding: &mut Encoding,
    faculty: usize,
    days_to_check: Days,
) -> Result<HashMap<usize, i32>> {
    // Create the map of time slot vars we'll return
    let mut time_slot_to_var: HashMap<usize, i32> = HashMap::new();

    // Create mappings to help with encoding
    let mut var_to_section_time_vars: HashMap<i32, Vec<i32>> = HashMap::new();

    // For each section taught by this faculty
    for &section in &input.faculty[faculty].sections {
        // For each time slot available to this section
        for &TimeSlotWithOptionalPriority { time_slot, .. } in &input.sections[section].time_slots {
            let time_slot_days = input.time_slots[time_slot].days;

            // Only consider time slots that meet on at least one day in days_to_check
            if !days_to_check.has_common_day(&time_slot_days) {
                continue;
            }

            // Get or create a variable for this time slot
            if let Entry::Vacant(e) = time_slot_to_var.entry(time_slot) {
                let var = encoding.new_var();
                e.insert(var);
                var_to_section_time_vars.insert(var, Vec::new());
            }

            // Get the section-time variable
            if !encoding.section_time_vars.contains_key(&(section, time_slot)) {
                return err(format!("Missing variable for section {}, time slot {}", section, time_slot));
            }

            // Record section-time variable for encoding
            let time_var = encoding.section_time_vars[&(section, time_slot)];
            var_to_section_time_vars.get_mut(&time_slot_to_var[&time_slot]).unwrap().push(time_var);
        }
    }

    // Encode the constraints
    for (var, section_time_vars) in var_to_section_time_vars {
        if section_time_vars.is_empty() {
            continue;
        }

        // Encode var -> (section1_time OR section2_time OR ...)
        // i.e., !var OR section1_time OR section2_time OR ...
        let mut clause = vec![-var];
        clause.extend(&section_time_vars);
        encoding.add_clause(clause);

        // Encode: (any of the section-time assignments) -> var
        // i.e., (!section1_time AND !section2_time AND ...) OR faculty_time_var
        // i.e., (!section1_time OR var) AND (!section2_time OR var) AND ...
        for &section_time_var in &section_time_vars {
            encoding.add_clause(vec![-section_time_var, var]);
        }
    }

    Ok(time_slot_to_var)
}

// Find clusters of time slots on a specific day.
//
// A cluster is a group of time slots that are close together in time (the gap between
// adjacent time slots is <= max_gap_within_cluster).
fn get_time_slot_clusters(
    input: &Input,
    time_slots: &[usize],
    day: u8,
    max_gap_within_cluster: Duration,
) -> Result<Vec<(Time, Time)>> {
    // Filter time slots to only those that include the specified day
    let mut day_intervals = Vec::new();

    for &ts in time_slots {
        if ts >= input.time_slots.len() {
            return err(format!("Time slot index {} out of bounds", ts));
        }

        let time_slot = &input.time_slots[ts];

        // Skip if this time slot doesn't include the specified day
        if !time_slot.days.contains(day) {
            continue;
        }

        let start_time = time_slot.start_time;
        let end_time = start_time + time_slot.duration;

        day_intervals.push((start_time, end_time));
    }

    // Sort intervals by start time
    day_intervals.sort_by_key(|&(start, _)| start);

    // Check for overlapping intervals
    for i in 1..day_intervals.len() {
        let prev_end = day_intervals[i - 1].1;
        let curr_start = day_intervals[i].0;

        if curr_start.minutes < prev_end.minutes {
            let (a, b) = day_intervals[i - 1];
            let (c, d) = day_intervals[i];
            return err(format!("Overlapping time slots detected on day {}: {}–{} and {}–{}", day, a, b, c, d));
        }
    }

    // If no intervals, return empty list
    if day_intervals.is_empty() {
        return Ok(Vec::new());
    }

    // Merge intervals that are close together
    let mut clusters = Vec::new();
    let mut current_cluster_start = day_intervals[0].0;
    let mut current_cluster_end = day_intervals[0].1;

    for (current_start, current_end) in day_intervals.iter().skip(1) {
        // Calculate gap
        let gap = Duration::new(current_start.minutes.saturating_sub(current_cluster_end.minutes));

        // Compare directly
        if gap.minutes <= max_gap_within_cluster.minutes {
            // If gap is small enough, extend the current cluster
            current_cluster_end = *current_end;
        } else {
            // Gap is too large, start a new cluster
            clusters.push((current_cluster_start, current_cluster_end));
            current_cluster_start = *current_start;
            current_cluster_end = *current_end;
        }
    }

    // Add the final cluster
    clusters.push((current_cluster_start, current_cluster_end));

    Ok(clusters)
}

// Project each section onto one day before combining choices. The empty
// day must participate when deciding whether a penalty is unavoidable.
fn day_patterns(input: &Input, pins: &PlacementPins, faculty: usize, day: u8) -> BTreeSet<Vec<usize>> {
    let mut patterns = BTreeSet::from([Vec::new()]);
    for &section in &input.faculty[faculty].sections {
        let choices: BTreeSet<_> = slot_choices(input, pins, section)
            .into_iter()
            .map(|slot| slot.filter(|&t| input.time_slots[t].days.contains(day)))
            .collect();
        let mut next = BTreeSet::new();
        for slots in patterns {
            for &choice in &choices {
                let mut selected = slots.clone();
                if let Some(t) = choice {
                    if slots.iter().any(|&other| input.time_slot_conflicts[t][other]) {
                        continue;
                    }
                    let Err(index) = slots.binary_search(&t) else { continue };
                    selected.insert(index, t);
                }
                next.insert(selected);
            }
        }
        patterns = next;
    }
    patterns
}

fn encode_faculty_cluster_helper(
    input: &Input,
    encoding: &mut Encoding,
    faculty: usize,
    days_to_check: Days,
    max_gap_within_cluster: Duration,
    priority: u8,
    pins: &PlacementPins,
    violation_counter: impl Fn(&[(Time, Time)], u8) -> usize,
    description_generator: impl Fn(usize, u8) -> String,
) -> Result<()> {
    let owner = input.faculty.get(faculty).ok_or("invalid cluster faculty")?;
    let mut vars = None;
    for day in days_to_check {
        let mut rows = Vec::new();
        for slots in day_patterns(input, pins, faculty, day) {
            let clusters = get_time_slot_clusters(input, &slots, day, max_gap_within_cluster)?;
            rows.push((slots, violation_counter(&clusters, day)));
        }
        encode_table(
            encoding,
            priority,
            rows,
            |n| format!("{} {}", owner.name, description_generator(n, day)),
            |e| {
                if vars.is_none() {
                    vars = Some(make_faculty_time_slot_vars(input, e, faculty, days_to_check)?);
                }
                Ok(vars
                    .as_ref()
                    .unwrap()
                    .iter()
                    .filter(|(slot, _)| input.time_slots[**slot].days.contains(day))
                    .map(|(&slot, &var)| (slot, var))
                    .collect::<Vec<_>>())
            },
            |links, slots| {
                links.iter().map(|&(slot, var)| if slots.binary_search(&slot).is_ok() { -var } else { var }).collect()
            },
        )?;
    }
    Ok(())
}

// Extension trait to add common day operations
trait DaysExt {
    fn has_common_day(&self, other: &Days) -> bool;
}

impl DaysExt for Days {
    fn has_common_day(&self, other: &Days) -> bool {
        (self.days & other.days) != 0
    }
}

// Faculty Cluster and Gap constraint encoders

// Encode a faculty cluster too short constraint.
//
// A faculty cluster too short constraint specifies that a faculty member should not
// have continuous teaching blocks (clusters) that are shorter than a specified duration.
// The first "too short" cluster per day is allowed without penalty.
fn encode_faculty_cluster_too_short(
    input: &Input,
    encoding: &mut Encoding,
    priority: u8,
    faculty: usize,
    days_to_check: Days,
    min_duration: Duration,
    max_gap_within_cluster: Duration,
    pins: &PlacementPins,
) -> Result<()> {
    // Validate specific inputs for this constraint type
    if min_duration.minutes == 0 {
        return err(format!("Non-positive minimum duration for faculty {}", input.faculty[faculty].name));
    }

    // Count this preference independently of other minimum-cluster preferences.
    // The first short cluster for this preference and day is allowed without penalty.
    let count_too_short_clusters =
        move |clusters: &[(Time, Time)], _day: u8| count_clusters_shorter_than(clusters, min_duration);

    // Create a function that generates descriptions for violations
    let generate_too_short_description = move |i: usize, day: u8| -> String {
        // Convert day number to name for readability
        let day_name = match day {
            0 => "Monday",
            1 => "Tuesday",
            2 => "Wednesday",
            3 => "Thursday",
            4 => "Friday",
            5 => "Saturday",
            6 => "Sunday",
            _ => "Unknown day",
        };

        // Note: For "too short", i starts at 1 but describes the 2nd violation on that day
        // because the first violation is allowed without penalty
        if i == 1 {
            format!("has a teaching cluster shorter than {} on {}", min_duration, day_name)
        } else if i == 2 {
            format!("has a 2nd short teaching cluster on {}", day_name)
        } else if i == 3 {
            format!("has a 3rd short teaching cluster on {}", day_name)
        } else {
            format!("has a {}th short teaching cluster on {}", i + 1, day_name)
        }
    };

    // Use the helper function to handle the encoding
    encode_faculty_cluster_helper(
        input,
        encoding,
        faculty,
        days_to_check,
        max_gap_within_cluster,
        priority,
        pins,
        count_too_short_clusters,
        generate_too_short_description,
    )
}

fn count_clusters_shorter_than(clusters: &[(Time, Time)], min_duration: Duration) -> usize {
    clusters.iter().filter(|&&(start_time, end_time)| end_time - start_time < min_duration).count().saturating_sub(1)
}

// Create variables that represent when a faculty member's sections are scheduled on specific days.
fn make_faculty_section_day_vars(
    input: &Input,
    encoding: &mut Encoding,
    faculty: usize,
    days_to_check: Days,
) -> Result<HashMap<(usize, u8), i32>> {
    // Create the map of vars we'll return
    let mut section_day_to_var: HashMap<(usize, u8), i32> = HashMap::new();

    // Create mappings to help with encoding
    let mut var_to_time_slot_vars: HashMap<i32, Vec<i32>> = HashMap::new();

    // For each section taught by this faculty
    for &section in &input.faculty[faculty].sections {
        // For each day of interest
        for day in days_to_check.into_iter() {
            // For each time slot available to this section
            for &TimeSlotWithOptionalPriority { time_slot, .. } in &input.sections[section].time_slots {
                let time_slot_days = &input.time_slots[time_slot].days;

                // Skip time slots that don't include this day
                if !time_slot_days.contains(day) {
                    continue;
                }

                // Get or create a variable for this (section, day)
                if let Entry::Vacant(e) = section_day_to_var.entry((section, day)) {
                    let var = encoding.new_var();
                    e.insert(var);
                    var_to_time_slot_vars.insert(var, Vec::new());
                }

                // Get the section-time variable - must exist if we've initialized correctly
                if !encoding.section_time_vars.contains_key(&(section, time_slot)) {
                    return err(format!("Missing variable for section {}, time slot {}", section, time_slot));
                }

                // Record section-time variable for encoding
                let time_var = encoding.section_time_vars[&(section, time_slot)];
                var_to_time_slot_vars.get_mut(&section_day_to_var[&(section, day)]).unwrap().push(time_var);
            }
        }
    }

    // Encode the constraints
    for (&var, time_slot_vars) in &var_to_time_slot_vars {
        if time_slot_vars.is_empty() {
            continue;
        }

        // Encode var -> (time_slot_1 OR time_slot_2 OR ...)
        // i.e., !var OR time_slot_1 OR time_slot_2 OR ...
        let mut clause = vec![-var];
        clause.extend(time_slot_vars);
        encoding.add_clause(clause);

        // Encode: (any of the time slots) -> var
        // i.e., (!time_slot_1 AND !time_slot_2 AND ...) OR section_day_var
        // i.e., (!time_slot_1 OR var) AND (!time_slot_2 OR var) AND ...
        for &time_var in time_slot_vars {
            encoding.add_clause(vec![-time_var, var]);
        }
    }

    Ok(section_day_to_var)
}

fn encode_faculty_evenly_spread(
    input: &Input,
    encoding: &mut Encoding,
    priority: u8,
    faculty: usize,
    days: Days,
    pins: &PlacementPins,
) -> Result<()> {
    let owner = input.faculty.get(faculty).ok_or("invalid even spread faculty")?;
    if owner.sections.len() < 3 || days.len() < 2 {
        return Ok(());
    }
    // Collapse different starts with identical checked days. A section
    // entirely outside the mask contributes zero, just like a pinned absence.
    let choices = owner.sections.iter().map(|&section| {
        slot_choices(input, pins, section)
            .into_iter()
            .map(|slot| slot.map_or(0, |t| input.time_slots[t].days.days & days.days))
            .unique()
            .collect::<Vec<_>>()
    });
    let mut rows = Vec::new();
    for masks in choices.multi_cartesian_product() {
        let mut min = usize::MAX;
        let mut max = 0;
        for day in days {
            let count = masks.iter().filter(|&&m| m & (1 << day) != 0).count();
            if count > 0 {
                min = min.min(count);
                max = max.max(count);
            }
        }
        rows.push((masks, usize::from(max.saturating_sub(min) > 1)));
    }
    encode_table(
        encoding,
        priority,
        rows,
        |_| format!("{} wants sections evenly spread across days", owner.name),
        |e| make_faculty_section_day_vars(input, e, faculty, days),
        |links, masks| {
            let mut clause = Vec::new();
            for (&section, &mask) in owner.sections.iter().zip(masks) {
                for day in days {
                    if let Some(&var) = links.get(&(section, day)) {
                        clause.push(if mask & (1 << day) == 0 { var } else { -var });
                    }
                }
            }
            clause
        },
    )
}

// Create variables that represent if a faculty is teaching in a specific room at a specific time.
//
// These variables are true if and only if at least one section taught by this faculty
// is scheduled in the given room at the given time slot.
fn make_faculty_room_time_vars(
    input: &Input,
    encoding: &mut Encoding,
    faculty: usize,
    days_to_check: Days,
) -> Result<HashMap<(usize, usize), i32>> {
    // Create the map of variables we'll return
    let mut room_time_to_var: HashMap<(usize, usize), i32> = HashMap::new();

    // Create mappings to help with encoding
    let mut var_to_section_room_time_pairs: HashMap<i32, Vec<(i32, i32)>> = HashMap::new();

    // For each section taught by this faculty
    for &section in &input.faculty[faculty].sections {
        // For each room available to this section
        for &RoomWithOptionalPriority { room, .. } in &input.sections[section].rooms {
            // Get the room variable
            if !encoding.section_room_vars.contains_key(&(section, room)) {
                continue;
            }
            let room_var = encoding.section_room_vars[&(section, room)];

            // For each time slot available to this section
            for &TimeSlotWithOptionalPriority { time_slot, .. } in &input.sections[section].time_slots {
                let time_slot_days = input.time_slots[time_slot].days;

                // Only consider time slots that meet on at least one day in days_to_check
                if !days_to_check.has_common_day(&time_slot_days) {
                    continue;
                }

                // Get the time slot variable
                if !encoding.section_time_vars.contains_key(&(section, time_slot)) {
                    continue;
                }
                let time_var = encoding.section_time_vars[&(section, time_slot)];

                // Get or create a variable for this (room, time_slot) combination
                if let Entry::Vacant(e) = room_time_to_var.entry((room, time_slot)) {
                    let var = encoding.new_var();
                    e.insert(var);
                    var_to_section_room_time_pairs.insert(var, Vec::new());
                }

                // Record this (section_room, section_time) pair for encoding
                var_to_section_room_time_pairs
                    .get_mut(&room_time_to_var[&(room, time_slot)])
                    .unwrap()
                    .push((room_var, time_var));
            }
        }
    }

    // Now add the clauses that define these variables
    for (frt_var, section_pairs) in var_to_section_room_time_pairs {
        // For each section's (room_var, time_var) pair:
        // (section_room AND section_time) → faculty_room_time
        // Equivalent to: (!section_room OR !section_time OR faculty_room_time)
        for (room_var, time_var) in section_pairs {
            encoding.add_clause(vec![-room_var, -time_var, frt_var]);
        }

        // faculty_room_time → OR(section_room AND section_time)
        // This direction is not strictly necessary for the encoding to work
        // and would require complex clauses, so we skip it as in the Python version
    }

    Ok(room_time_to_var)
}

pub struct BackToBackSectionPair {
    // The day of the week (0-6)
    pub day: u8,

    // The section pair
    pub sections: [usize; 2],

    // Rooms they have in common
    pub common_rooms: Vec<usize>,
}

// Find all pairs of sections that are back-to-back on the same day for this faculty,
// along with their common valid rooms.
fn get_back_to_back_section_pairs(
    input: &Input,
    faculty: usize,
    days_to_check: Days,
    max_gap: Duration,
) -> Result<Vec<BackToBackSectionPair>> {
    // Validate inputs
    if faculty >= input.faculty.len() {
        return err(format!("Faculty index {} not found in input", faculty));
    }
    if days_to_check.is_empty() {
        return err(format!("Empty days_to_check for faculty {}", input.faculty[faculty].name));
    }

    // Get all sections for this faculty
    let faculty_sections = &input.faculty[faculty].sections;

    // Skip if faculty only has 0 or 1 section
    if faculty_sections.len() <= 1 {
        return Ok(Vec::new());
    }

    let mut result = Vec::new();

    // For each pair of sections
    for (i, &section_a) in faculty_sections.iter().enumerate() {
        for &section_b in faculty_sections.iter().skip(i + 1) {
            // Find rooms that both sections can use without preferences
            let mut common_rooms = Vec::new();
            for RoomWithOptionalPriority { room: room_a, priority: prio_a } in &input.sections[section_a].rooms {
                // Only consider rooms with no priority (no preference against)
                if prio_a.is_some() {
                    continue;
                }

                // Check if this room is also available to section_b without preference
                for RoomWithOptionalPriority { room: room_b, priority: prio_b } in &input.sections[section_b].rooms {
                    if room_a == room_b && prio_b.is_none() {
                        common_rooms.push(*room_a);
                        break;
                    }
                }
            }

            // Skip if no common valid rooms
            if common_rooms.is_empty() {
                continue;
            }

            // Check each day in days_to_check
            for day in days_to_check.into_iter() {
                // Get time slots that meet on this day
                let a_day_slots: Vec<_> = input.sections[section_a]
                    .time_slots
                    .iter()
                    .filter(|ts| input.time_slots[ts.time_slot].days.contains(day))
                    .collect();

                let b_day_slots: Vec<_> = input.sections[section_b]
                    .time_slots
                    .iter()
                    .filter(|ts| input.time_slots[ts.time_slot].days.contains(day))
                    .collect();

                // Skip if either section has no time slots on this day
                if a_day_slots.is_empty() || b_day_slots.is_empty() {
                    continue;
                }

                // Check if they can be back-to-back (a before b)
                let mut found_pair = false;
                for ts_a in &a_day_slots {
                    let a_end = input.time_slots[ts_a.time_slot].start_time + input.time_slots[ts_a.time_slot].duration;

                    for ts_b in &b_day_slots {
                        let b_start = input.time_slots[ts_b.time_slot].start_time;

                        // Check if a ends before b starts
                        if a_end.minutes <= b_start.minutes {
                            // Calculate the gap
                            let gap = Duration::new(b_start.minutes.saturating_sub(a_end.minutes));

                            // If the gap is within our max_gap, this pair is back-to-back
                            if gap.minutes <= max_gap.minutes {
                                result.push(BackToBackSectionPair {
                                    day,
                                    sections: [section_a, section_b],
                                    common_rooms: common_rooms.clone(),
                                });
                                found_pair = true;
                                break;
                            }
                        }
                    }

                    if found_pair {
                        break;
                    }
                }

                // Check the reverse order (b before a) if no pair found yet
                if !found_pair {
                    for ts_b in &b_day_slots {
                        let b_end =
                            input.time_slots[ts_b.time_slot].start_time + input.time_slots[ts_b.time_slot].duration;

                        for ts_a in &a_day_slots {
                            let a_start = input.time_slots[ts_a.time_slot].start_time;

                            // Check if b ends before a starts
                            if b_end.minutes <= a_start.minutes {
                                // Calculate the gap
                                let gap = Duration::new(a_start.minutes.saturating_sub(b_end.minutes));

                                // If the gap is within our max_gap, this pair is back-to-back
                                if gap.minutes <= max_gap.minutes {
                                    result.push(BackToBackSectionPair {
                                        day,
                                        sections: [section_b, section_a],
                                        common_rooms: common_rooms.clone(),
                                    });
                                    found_pair = true;
                                    break;
                                }
                            }
                        }

                        if found_pair {
                            break;
                        }
                    }
                }
            }
        }
    }

    Ok(result)
}

// Check if two time slots are back-to-back (within max_gap of each other).
fn is_back_to_back(input: &Input, ts1: usize, ts2: usize, max_gap: Duration) -> bool {
    // Get time slot objects
    let time_slot1 = &input.time_slots[ts1];
    let time_slot2 = &input.time_slots[ts2];

    // Get start and end times
    let start1 = time_slot1.start_time;
    let end1 = start1 + time_slot1.duration;
    let start2 = time_slot2.start_time;
    let end2 = start2 + time_slot2.duration;

    // Check if they share any days
    let common_days = time_slot1.days.intersect(&time_slot2.days);
    if common_days.is_empty() {
        return false;
    }

    // Check if they are back-to-back
    if end1.minutes <= start2.minutes {
        let gap = Duration::new(start2.minutes.saturating_sub(end1.minutes));
        return gap.minutes <= max_gap.minutes;
    } else if end2.minutes <= start1.minutes {
        let gap = Duration::new(start1.minutes.saturating_sub(end2.minutes));
        return gap.minutes <= max_gap.minutes;
    }

    // Overlapping time slots are not back-to-back
    false
}

// Encode a faculty no room switch constraint.
//
// A faculty no room switch constraint specifies that a faculty member should not
// have to switch rooms between back-to-back classes, where back-to-back means the
// gap between classes is <= max_gap_within_cluster. This function creates one hallpass
// for each section pair and checked day, then adds clauses to enforce that the pair's
// hallpass is true when the faculty member teaches those consecutive classes in
// different rooms.
pub fn encode_faculty_no_room_switch(
    input: &Input,
    encoding: &mut Encoding,
    priority: u8,
    faculty: usize,
    days_to_check: Days,
    max_gap_within_cluster: Duration,
) -> Result<()> {
    // Validate inputs
    if faculty >= input.faculty.len() {
        return err(format!("Faculty index {} not found in input", faculty));
    }

    // Skip if faculty has only one section (can't have room switches)
    if input.faculty[faculty].sections.len() <= 1 {
        return err(format!(
            "Faculty {} should not have no room switch criterion with < 2 sections",
            input.faculty[faculty].name
        ));
    }

    let faculty_name = &input.faculty[faculty].name;

    // Create faculty_room_time variables
    let faculty_room_time_vars = make_faculty_room_time_vars(input, encoding, faculty, days_to_check)?;

    // If no faculty_room_time variables were created, complain
    if faculty_room_time_vars.is_empty() {
        return err(format!(
            "{} no room switch constraint found no rooms/time slots to consider",
            input.faculty[faculty].name
        ));
    }

    // Get all back-to-back section pairs with their common valid rooms
    let back_to_back_section_pairs =
        get_back_to_back_section_pairs(input, faculty, days_to_check, max_gap_within_cluster)?;

    // For each back-to-back section pair:
    for BackToBackSectionPair { day, sections, common_rooms } in back_to_back_section_pairs {
        let [section1, section2] = sections;
        let mut hallpass = None;

        // Skip if no common rooms (shouldn't happen due to filtering in get_back_to_back_section_pairs)
        if common_rooms.is_empty() {
            continue;
        }

        // Get available time slots for these sections on this day
        let section1_time_slots: Vec<_> = input.sections[section1]
            .time_slots
            .iter()
            .filter(|ts| input.time_slots[ts.time_slot].days.contains(day))
            .map(|ts| ts.time_slot)
            .collect();

        let section2_time_slots: Vec<_> = input.sections[section2]
            .time_slots
            .iter()
            .filter(|ts| input.time_slots[ts.time_slot].days.contains(day))
            .map(|ts| ts.time_slot)
            .collect();

        // For each possible time slot assignment to these sections
        for &ts1 in &section1_time_slots {
            for &ts2 in &section2_time_slots {
                // Skip if time slots don't form a back-to-back pair
                if !is_back_to_back(input, ts1, ts2, max_gap_within_cluster) {
                    continue;
                }

                // For each possible room assignment, check if using different rooms
                for &RoomWithOptionalPriority { room: room1, .. } in &input.sections[section1].rooms {
                    for &RoomWithOptionalPriority { room: room2, .. } in &input.sections[section2].rooms {
                        // Skip if it's the same room (no switch)
                        if room1 == room2 {
                            continue;
                        }

                        // Get section-room and section-time variables
                        if !encoding.section_room_vars.contains_key(&(section1, room1))
                            || !encoding.section_time_vars.contains_key(&(section1, ts1))
                            || !encoding.section_room_vars.contains_key(&(section2, room2))
                            || !encoding.section_time_vars.contains_key(&(section2, ts2))
                        {
                            continue;
                        }

                        let sr1_var = encoding.section_room_vars[&(section1, room1)];
                        let st1_var = encoding.section_time_vars[&(section1, ts1)];
                        let sr2_var = encoding.section_room_vars[&(section2, room2)];
                        let st2_var = encoding.section_time_vars[&(section2, ts2)];

                        // A wider pair is not consecutive when another assigned class lies
                        // entirely between it on this day. Those assignment variables make
                        // the clause true and leave the adjacent pairs to enforce room use.
                        let time1 = &input.time_slots[ts1];
                        let time2 = &input.time_slots[ts2];
                        let (earlier_end, later_start) = if time1.start_time <= time2.start_time {
                            (time1.start_time + time1.duration, time2.start_time)
                        } else {
                            (time2.start_time + time2.duration, time1.start_time)
                        };
                        let mut clause = vec![-sr1_var, -st1_var, -sr2_var, -st2_var];
                        for &other_section in &input.faculty[faculty].sections {
                            if other_section == section1 || other_section == section2 {
                                continue;
                            }
                            for option in &input.sections[other_section].time_slots {
                                let other = &input.time_slots[option.time_slot];
                                let other_end = other.start_time + other.duration;
                                if other.days.contains(day)
                                    && other.start_time >= earlier_end
                                    && other_end <= later_start
                                    && let Some(&var) =
                                        encoding.section_time_vars.get(&(other_section, option.time_slot))
                                {
                                    clause.push(var);
                                }
                            }
                        }
                        let hallpass = *hallpass.get_or_insert_with(|| {
                            let day_name = match day {
                                0 => "Monday",
                                1 => "Tuesday",
                                2 => "Wednesday",
                                3 => "Thursday",
                                4 => "Friday",
                                5 => "Saturday",
                                6 => "Sunday",
                                _ => unreachable!("only 7 days in a week"),
                            };
                            encoding.new_hallpass(
                                priority,
                                format!(
                                    "{} should not switch rooms between {} and {} on {}",
                                    faculty_name,
                                    input.sections[section1].name,
                                    input.sections[section2].name,
                                    day_name,
                                ),
                            )
                        });
                        clause.push(hallpass);
                        encoding.add_clause(clause);
                    }
                }
            }
        }
    }

    Ok(())
}

// Encode a faculty too many rooms constraint.
//
// A faculty too many rooms constraint specifies that a faculty member should not
// be scheduled in more than a minimum necessary number of rooms. This function
// creates room usage variables and adds constraints to enforce that the number of
// rooms used does not exceed the desired maximum, or the hallpass variable must be true.
fn encode_faculty_too_many_rooms(
    input: &Input,
    encoding: &mut Encoding,
    priority: u8,
    faculty: usize,
    desired_max_rooms: usize,
) -> Result<()> {
    // Add the problem to the encoding
    let faculty_name = &input.faculty[faculty].name;
    let rooms_suffix = if desired_max_rooms == 1 { "" } else { "s" };
    let hallpass = encoding.new_hallpass(
        priority,
        format!("{} should use at most {} room{}", faculty_name, desired_max_rooms, rooms_suffix),
    );

    // Validate inputs
    if faculty >= input.faculty.len() {
        return err(format!("Faculty index {} not found in input", faculty));
    }
    if desired_max_rooms == 0 {
        return err(format!("Non-positive desired_max_rooms for faculty {}", faculty_name));
    }
    if desired_max_rooms >= input.faculty[faculty].sections.len() {
        return err(format!("desired_max_rooms == # of sections for {} with too many rooms criterion", faculty_name));
    }

    // Get the faculty's sections
    let faculty_sections = &input.faculty[faculty].sections;

    // Skip if faculty has no sections
    if faculty_sections.is_empty() {
        return Ok(());
    }

    // Get all potential rooms this faculty could be assigned
    let mut potential_rooms = HashSet::new();
    for &section in faculty_sections {
        if section >= input.sections.len() {
            return err(format!("Section index {} out of bounds", section));
        }

        for room_with_opt_priority in &input.sections[section].rooms {
            potential_rooms.insert(room_with_opt_priority.room);
        }
    }

    // Skip if no available rooms or just one room (constraint is trivially satisfied)
    if potential_rooms.len() <= 1 {
        return Ok(());
    }

    // Skip if the desired max is greater than or equal to the number of potential rooms
    // (constraint is trivially satisfied)
    if desired_max_rooms >= potential_rooms.len() {
        return Ok(());
    }

    // Create variables for "faculty uses this room"
    let mut faculty_room_vars = HashMap::new();
    for &room in &potential_rooms {
        faculty_room_vars.insert(room, encoding.new_var());
    }

    // For each section, connect the section-room variables to the faculty-room variables
    for &section in faculty_sections {
        for &RoomWithOptionalPriority { room, .. } in &input.sections[section].rooms {
            if !potential_rooms.contains(&room) {
                continue;
            }

            // Get the section-room variable
            if !encoding.section_room_vars.contains_key(&(section, room)) {
                return err(format!("Missing variable for section {}, room {}", section, room));
            }
            let section_room_var = encoding.section_room_vars[&(section, room)];

            // Connect: section_room_var -> faculty_room_var
            // If this section is assigned to this room, then the faculty uses this room
            // Equivalent to: !section_room_var OR faculty_room_var
            encoding.add_clause(vec![-section_room_var, faculty_room_vars[&room]]);
        }
    }

    // For each room, connect the faculty-room variable to at least one section-room variable
    for &room in &potential_rooms {
        // Collect all section-room variables for this room and faculty
        let mut section_room_vars = Vec::new();
        for &section in faculty_sections {
            if input.sections[section].rooms.iter().any(|r| r.room == room) {
                if !encoding.section_room_vars.contains_key(&(section, room)) {
                    return err(format!("Missing variable for section {}, room {}", section, room));
                }
                section_room_vars.push(encoding.section_room_vars[&(section, room)]);
            }
        }

        // If no sections can use this room, the faculty-room variable must be false
        if section_room_vars.is_empty() {
            encoding.add_clause(vec![-faculty_room_vars[&room]]);
            continue;
        }

        // faculty_room_var -> (section1_room OR section2_room OR ...)
        // If faculty uses this room, at least one section must be assigned to it
        // Equivalent to: !faculty_room_var OR section1_room OR section2_room OR ...
        let mut clause = vec![-faculty_room_vars[&room]];
        clause.extend_from_slice(&section_room_vars);
        encoding.add_clause(clause);
    }

    // If there are more potential rooms than the desired maximum, apply the constraint
    if faculty_room_vars.len() > desired_max_rooms {
        // Apply the at-most-k constraint using the totalizer encoding
        // We give it our hallpass variable
        let faculty_room_var_values: Vec<i32> = faculty_room_vars.values().copied().collect();
        encoding.totalizer_at_most_k(&faculty_room_var_values, desired_max_rooms, Some(hallpass));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{Faculty, Room, Section, Time, TimeSlot, TimeSlotWithOptionalPriority};
    use crate::shared_day_off_tests::owned_input;

    #[test]
    fn constant_day_tables_need_no_links_and_preserve_unavoidable_cost() {
        let input = owned_input();
        let days = Days::parse("MT").unwrap();
        for (slot, cost) in [(Some(0), 0), (Some(1), 1), (None, 0)] {
            let pins = PlacementPins::from([(0, (Some(0), None)), (1, (slot, None))]);
            let mut encoding = Encoding::new();
            encode_faculty_days_off(&input, &mut encoding, 10, 0, days, 1, &pins).unwrap();
            assert!(encoding.faculty_day_vars.is_empty());
            assert_eq!(encoding.last_var, cost);
            assert_eq!(encoding.clauses, if cost == 1 { vec![vec![1]] } else { vec![] });
        }
    }

    #[test]
    fn trivial_intervals_patterns_and_conflicts_allocate_nothing() {
        let input = owned_input();
        let mut encoding = Encoding::new();
        let pins = PlacementPins::from([(0, (None, None))]);
        encode_faculty_cluster_too_short(
            &input,
            &mut encoding,
            10,
            0,
            Days::parse("MT").unwrap(),
            Duration::new(90),
            Duration::new(50),
            &pins,
        )
        .unwrap();
        encode_conflict(&input, &mut encoding, 1, [0, 1], &pins).unwrap();
        encode_time_pattern_match(&input, &mut encoding, 10, &[0, 1]).unwrap();
        assert!(encoding.hallpass_order.is_empty());
        assert_eq!(encoding.last_var, 0);
        assert!(encoding.clauses.is_empty());
    }

    #[test]
    fn three_sections_can_have_a_three_to_one_split() {
        let mut input = owned_input();
        input.faculty[0].sections.push(2);
        input.time_slots[0].days = Days::parse("MT").unwrap();
        for (i, slot) in input.time_slots.iter_mut().enumerate().skip(1) {
            slot.days = Days::parse("M").unwrap();
            slot.start_time = Time::new(540 + 60 * i as u16);
        }
        for (last, cost) in [(Some(2), 1), (None, 0)] {
            let pins = PlacementPins::from([(0, (Some(0), None)), (1, (Some(1), None)), (2, (last, None))]);
            let mut encoding = Encoding::new();
            encode_faculty_evenly_spread(&input, &mut encoding, 10, 0, Days::parse("MT").unwrap(), &pins).unwrap();
            assert_eq!(encoding.last_var, cost);
        }
    }

    fn section(name: &str, time_slot: usize, rooms: &[usize]) -> Section {
        Section {
            name: name.to_string(),
            credit_hours: Some(CreditHours::new(3.0)),
            rooms: rooms.iter().map(|&room| RoomWithOptionalPriority { room, priority: None }).collect(),
            time_slots: vec![TimeSlotWithOptionalPriority { time_slot, priority: None }],
            faculty: vec![0],
            hard_conflicts: vec![],
            criteria: vec![],
            neighbors: vec![],
        }
    }

    #[test]
    fn nested_minimum_cluster_lengths_score_a_four_hour_cluster_at_only_the_longest_threshold() {
        let clusters = [(Time::new(0), Time::new(75)), (Time::new(180), Time::new(420))];

        assert_eq!(count_clusters_shorter_than(&clusters, Duration::new(105)), 0);
        assert_eq!(count_clusters_shorter_than(&clusters, Duration::new(240)), 0);
        assert_eq!(count_clusters_shorter_than(&clusters, Duration::new(330)), 1);
    }

    #[test]
    fn nested_minimum_cluster_lengths_score_a_two_and_a_half_hour_cluster_at_both_longer_thresholds() {
        let clusters = [(Time::new(0), Time::new(75)), (Time::new(180), Time::new(330))];

        assert_eq!(count_clusters_shorter_than(&clusters, Duration::new(105)), 0);
        assert_eq!(count_clusters_shorter_than(&clusters, Duration::new(240)), 1);
        assert_eq!(count_clusters_shorter_than(&clusters, Duration::new(330)), 1);
    }

    #[test]
    fn no_room_switch_clause_allows_an_intervening_class() {
        let monday = Days::parse("M").unwrap();
        let input = Input {
            term_name: "test".to_string(),
            rooms: vec![Room { name: "A".to_string() }, Room { name: "B".to_string() }],
            time_slots: (0..3)
                .map(|index| TimeSlot {
                    name: format!("T{index}"),
                    days: monday,
                    start_time: Time::new(index * 50),
                    duration: Duration::new(50),
                })
                .collect(),
            faculty: vec![Faculty { name: "Faculty".to_string(), sections: vec![0, 1, 2] }],
            sections: vec![section("A", 0, &[0, 1]), section("B", 1, &[]), section("C", 2, &[0, 1])],
            criteria: vec![],
            section_blocks: Vec::new(),
            #[cfg(feature = "search")]
            restricted_rooms: Default::default(),
            time_slot_conflicts: vec![vec![true, false, false], vec![false, true, false], vec![false, false, true]],
        };
        let mut encoding = Encoding::new();
        for (section, definition) in input.sections.iter().enumerate() {
            let time_var = encoding.new_var();
            encoding.section_time_vars.insert((section, section), time_var);
            for room in definition.rooms.iter().map(|option| option.room) {
                let room_var = encoding.new_var();
                encoding.section_room_vars.insert((section, room), room_var);
            }
        }
        let intervening_time = encoding.section_time_vars[&(1, 1)];
        let first_time = encoding.section_time_vars[&(0, 0)];
        let last_time = encoding.section_time_vars[&(2, 2)];
        let first_room = encoding.section_room_vars[&(0, 0)];
        let last_room = encoding.section_room_vars[&(2, 1)];

        encode_faculty_no_room_switch(&input, &mut encoding, 10, 0, monday, Duration::new(50)).unwrap();
        let hallpass = *encoding.hallpasses[&10].iter().next().unwrap();

        assert!(encoding.clauses.iter().any(|clause| {
            clause.contains(&-first_time)
                && clause.contains(&-last_time)
                && clause.contains(&-first_room)
                && clause.contains(&-last_room)
                && clause.contains(&intervening_time)
                && clause.contains(&hallpass)
        }));
    }

    #[test]
    fn no_room_switch_uses_one_hallpass_per_adjacent_pair_and_day() {
        let monday = Days::parse("M").unwrap();
        let input = Input {
            term_name: "test".to_string(),
            rooms: vec![Room { name: "A".to_string() }, Room { name: "B".to_string() }],
            time_slots: (0..3)
                .map(|index| TimeSlot {
                    name: format!("T{index}"),
                    days: monday,
                    start_time: Time::new(index * 50),
                    duration: Duration::new(50),
                })
                .collect(),
            faculty: vec![Faculty { name: "Faculty".to_string(), sections: vec![0, 1, 2] }],
            sections: vec![section("A", 0, &[0, 1]), section("B", 1, &[0, 1]), section("C", 2, &[0, 1])],
            criteria: vec![],
            section_blocks: Vec::new(),
            #[cfg(feature = "search")]
            restricted_rooms: Default::default(),
            time_slot_conflicts: vec![vec![true, false, false], vec![false, true, false], vec![false, false, true]],
        };
        let mut encoding = Encoding::new();
        for (section, definition) in input.sections.iter().enumerate() {
            let time_var = encoding.new_var();
            encoding.section_time_vars.insert((section, section), time_var);
            for room in definition.rooms.iter().map(|option| option.room) {
                let room_var = encoding.new_var();
                encoding.section_room_vars.insert((section, room), room_var);
            }
        }

        encode_faculty_no_room_switch(&input, &mut encoding, 10, 0, monday, Duration::new(0)).unwrap();

        let hallpasses = &encoding.hallpasses[&10];
        assert_eq!(hallpasses.len(), 2);
        assert!(encoding.problems.values().any(|(_, message)| message.contains("A and B on Monday")));
        assert!(encoding.problems.values().any(|(_, message)| message.contains("B and C on Monday")));
    }
}
