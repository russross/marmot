use crate::cnf::Encoding;
use crate::error::Result;
use crate::input::Input;
use crate::options::{RoomConflictEncoding, SatOpts};
use crate::sat_criteria::{SatCriteria, SatCriterion};
use crate::sat_encoders::encode_with_pins;
use crate::sat_solver::{
    PlacementPins, RestrictedRooms, create_basic_variables, encode_basic_constraints, encode_room_conflicts,
    encode_room_occupancy,
};
use crate::score::Score;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

// Only priority-level hallpass counters participate in the ordering experiment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TotalizerOrder {
    Default,
    Shuffle,
    Cluster,
}

impl FromStr for TotalizerOrder {
    type Err = &'static str;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        match value {
            "default" => Ok(Self::Default),
            "shuffle" => Ok(Self::Shuffle),
            "cluster" => Ok(Self::Cluster),
            _ => Err("expected default, shuffle, or cluster"),
        }
    }
}

impl fmt::Display for TotalizerOrder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Default => "default",
            Self::Shuffle => "shuffle",
            Self::Cluster => "cluster",
        })
    }
}

// Prefix boundaries exclude all clauses and variables belonging to later criteria.
struct PreparedLevel {
    clause_end: usize,
    last_var: i32,
    hallpasses: Vec<i32>,
}

pub(super) struct PreparedCnf {
    template: Encoding,
    levels: Vec<PreparedLevel>,
}

impl PreparedCnf {
    fn base(
        input: &Input,
        config: &SatOpts,
        pins: &PlacementPins,
        rooms: &RestrictedRooms,
        coverage: bool,
    ) -> Result<(Encoding, Vec<i32>)> {
        let mut template = Encoding::new();
        create_basic_variables(input, &mut template)?;
        let mut absences = BTreeMap::new();
        if coverage {
            for (i, section) in input.sections.iter().enumerate() {
                if !input.is_contained(i) && !pins.contains_key(&i) && !section.time_slots.is_empty() {
                    let absent = template.new_var();
                    absences.insert(i, absent);
                    if let Some(p) = input.partner(i) {
                        absences.insert(p.other, absent);
                    }
                }
            }
        }
        encode_basic_constraints(input, &mut template, pins, &absences)?;
        for (&(section, room), &incumbent_slot) in rooms {
            let room = template.section_room_vars[&(section, room)];
            let mut clause = vec![-room];
            if let Some(slot) = incumbent_slot {
                clause.push(template.section_time_vars[&(section, slot)]);
            }
            template.add_clause(clause);
        }
        match config.room_conflict_encoding {
            RoomConflictEncoding::Proxy => encode_room_occupancy(input, &mut template)?,
            RoomConflictEncoding::Direct => encode_room_conflicts(input, &mut template)?,
        }

        absences.retain(|i, _| !input.is_contained(*i));
        Ok((template, absences.into_values().collect()))
    }

    // Keep the ordinary hard rules at zero violations. Only the omission
    // literals enter the coverage counter. No preference encoders run here.
    #[cfg(feature = "worker")]
    pub fn coverage(input: &Input, config: &SatOpts, pins: &PlacementPins, rooms: &RestrictedRooms) -> Result<Self> {
        let (mut template, hallpasses) = Self::base(input, config, pins, rooms, true)?;
        let criteria = SatCriteria::from_input(input)?;
        for criterion in criteria.criteria_at_priority(0) {
            encode_with_pins(input, &mut template, criterion, pins)?;
        }
        for i in 0..template.hallpass_order.len() {
            template.add_clause(vec![-template.hallpass_order[i]]);
        }
        let level = PreparedLevel { clause_end: template.clauses.len(), last_var: template.last_var, hallpasses };
        Ok(Self { template, levels: vec![level] })
    }

    pub fn new(
        input: &Input,
        criteria: &SatCriteria,
        config: &SatOpts,
        pins: &PlacementPins,
        rooms: &RestrictedRooms,
    ) -> Result<Self> {
        let (mut template, _) = Self::base(input, config, pins, rooms, false)?;
        // Encode once in priority order so cached faculty-day links belong to
        // the first prefix that needs them, including shared faculty requests.
        let mut levels = Vec::new();
        for priority in 0..=criteria.max_priority() {
            let constraints = criteria.criteria_at_priority(priority);
            let mut groups = Vec::new();
            for criterion in constraints {
                let start = template.hallpass_order.len();
                encode_with_pins(input, &mut template, criterion, pins)?;
                groups.push(template.hallpass_order[start..].to_vec());
            }

            // A criterion's multiple hallpasses stay adjacent under clustering.
            // Shuffling uses a private per-priority RNG and does not perturb search RNGs.
            let mut hallpasses = match config.totalizer_order {
                TotalizerOrder::Cluster => {
                    let domains: Vec<Vec<usize>> =
                        constraints.iter().map(|c| participating_sections(input, c)).collect();
                    cluster_order(&domains).into_iter().flat_map(|i| groups[i].iter().copied()).collect()
                }
                _ => groups.into_iter().flatten().collect::<Vec<_>>(),
            };
            if config.totalizer_order == TotalizerOrder::Shuffle {
                fastrand::Rng::with_seed(config.shuffle_seed.wrapping_add(u64::from(priority)))
                    .shuffle(&mut hallpasses);
            }
            levels.push(PreparedLevel { clause_end: template.clauses.len(), last_var: template.last_var, hallpasses });
        }
        Ok(Self { template, levels })
    }

    pub fn hallpass_count(&self, priority: u8) -> usize {
        self.levels.get(priority as usize).map_or(0, |level| level.hallpasses.len())
    }

    pub fn instance(&self, limits: &Score, priority: u8) -> Encoding {
        // Copy prepared clauses without rerunning any criterion encoder. Later
        // priority variables must not collide with this probe's counter variables.
        let level = &self.levels[priority as usize];
        let mut encoding = self.template.clone();
        encoding.clauses.truncate(level.clause_end);
        encoding.last_var = level.last_var;
        encoding.hallpasses.retain(|&p, _| p <= priority);
        encoding.problems.retain(|_, (p, _)| *p <= priority);
        encoding.hallpass_order.retain(|&var| var <= level.last_var);
        encoding.faculty_day_vars.retain(|_, var| *var <= level.last_var);

        // Counting constraints are the only clauses constructed for each probe.
        for p in 0..=priority {
            let hallpasses = &self.levels[p as usize].hallpasses;
            let k = limits.levels[p as usize] as usize;
            if k == 0 {
                for &h in hallpasses {
                    encoding.add_clause(vec![-h]);
                }
            } else if k == 1 && hallpasses.len() <= 30 {
                encoding.pairwise_at_most_one(hallpasses);
            } else {
                encoding.ordered_totalizer_at_most_k(hallpasses, k, None);
            }
        }
        encoding
    }
}

// Section identities connect curriculum rules directly and faculty rules through
// every participating section. Deduplication prevents shared teaching double counts.
fn participating_sections(input: &Input, criterion: &SatCriterion) -> Vec<usize> {
    use SatCriterion::*;
    let mut sections = match criterion {
        OfferingConflict { criterion, .. } | BlockPreference { criterion, .. } => {
            input.criteria[*criterion].get_culpable_sections()
        }
        Conflict { sections, .. } => sections.to_vec(),
        AntiConflict { single, group, .. } => std::iter::once(*single).chain(group.iter().copied()).collect(),
        RoomPreference { section, .. } | TimeSlotPreference { section, .. } => vec![*section],
        TimePatternMatch { sections, .. } => sections.clone(),
        FacultySameDayOff { faculty, .. } => {
            faculty.iter().flat_map(|&f| input.faculty[f].sections.iter().copied()).collect()
        }
        FacultyDaysOff { faculty, .. }
        | FacultyEvenlySpread { faculty, .. }
        | FacultyNoRoomSwitch { faculty, .. }
        | FacultyTooManyRooms { faculty, .. }
        | FacultyIntervals { faculty, .. }
        | FacultyClusterTooShort { faculty, .. } => input.faculty[*faculty].sections.clone(),
    };
    sections.sort_unstable();
    sections.dedup();
    sections
}

// Keep runs sharing their first section intact while accumulating affinity
// between whole runs. This preserves the natural section-centered summaries.
fn cluster_order(domains: &[Vec<usize>]) -> Vec<usize> {
    let mut blocks: Vec<Vec<usize>> = Vec::new();
    for i in 0..domains.len() {
        if i == 0 || domains[i].first() != domains[i - 1].first() {
            blocks.push(Vec::new());
        }
        blocks.last_mut().unwrap().push(i);
    }
    let mut selected = vec![false; blocks.len()];
    let mut scores = vec![0usize; blocks.len()];
    let mut result = Vec::with_capacity(domains.len());
    for _ in 0..blocks.len() {
        let next = (0..blocks.len()).filter(|&i| !selected[i]).max_by_key(|&i| (scores[i], Reverse(i))).unwrap();
        selected[next] = true;
        result.extend(blocks[next].iter().copied());
        // Count shared incidences, retaining the weight of repeated sections.
        for i in 0..blocks.len() {
            for &a in &blocks[i] {
                for &b in &blocks[next] {
                    scores[i] += domains[a].iter().filter(|s| domains[b].contains(s)).count();
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{
        Days, Duration, Partner, RoomWithOptionalPriority, SectionBlock, Time, TimeSlot, TimeSlotWithOptionalPriority,
    };
    use crate::options::{KissatMode, MinimumHallpasses, Search};
    use crate::preparation::{compute_neighbors, group_interval_preferences};
    use crate::sat_solver::generate_schedule;
    use crate::score::{Criterion, FacultyPreference, FacultyPreferenceKind};
    use crate::shared_day_off_tests::owned_input;
    use crate::solver::{Schedule, move_section, revert_move, speculative_move_section};

    #[test]
    fn linear_hint_counts_occurrences_even_when_one_rule_generates_both() {
        let input = interval_input();
        let criteria = SatCriteria::from_input(&input).unwrap();
        assert_eq!(criteria.criteria_at_priority(15).len(), 1);
        let config = SatOpts {
            search: Search::Linear,
            stop_after_priority: Some(15),
            minimum_hallpasses: MinimumHallpasses::parse("15:2").unwrap(),
            ..SatOpts::default()
        };
        let schedule = generate_schedule(&config, &input, |_, _| Ok(())).unwrap();
        assert_eq!(schedule.optimum_score_prefix.len(), 15);
    }

    #[test]
    fn required_rooms_and_retained_destinations_constrain_pins() {
        let mut input = owned_input();
        input.criteria.clear();
        let criteria = SatCriteria::from_input(&input).unwrap();
        let rooms = RestrictedRooms::from([((0, 0), Some(1)), ((1, 1), None)]);
        let prepare = |pins: PlacementPins| PreparedCnf::new(&input, &criteria, &SatOpts::default(), &pins, &rooms);
        assert!(prepare(PlacementPins::from([(0, (Some(0), None))])).is_err());
        for (section, time, room, allowed) in [
            (0, Some(1), Some(0), true),
            (0, Some(2), Some(0), false),
            (0, Some(2), Some(1), true),
            (1, Some(1), Some(1), false),
            (1, None, None, true),
        ] {
            let prepared = prepare(PlacementPins::from([(section, (time, room))])).unwrap();
            let encoding = prepared.instance(&Score::new(), 0);
            let model = encoding.solve(KissatMode::Default).unwrap();
            assert_eq!(model.is_some(), allowed);
            if let Some(model) = model {
                for (&(s, option), var) in &encoding.section_room_vars {
                    if s == section {
                        assert_eq!(model.contains(var), room == Some(option));
                    }
                }
            }
        }
    }

    #[test]
    fn anti_conflict_requires_an_exact_slot_from_a_placed_overlapping_block() {
        let mut input = roomless_input();
        input.section_blocks = vec![SectionBlock::A, SectionBlock::Full, SectionBlock::B, SectionBlock::A];
        input.time_slots[1].days = input.time_slots[0].days;
        input.time_slots[1].start_time = Time::new(545);
        input.time_slot_conflicts[0][1] = true;
        input.time_slot_conflicts[1][0] = true;
        input.faculty.clear();
        for section in &mut input.sections {
            section.faculty.clear();
            section.criteria.clear();
            section.neighbors.clear();
        }
        input.criteria.push(Criterion::AntiConflict { priority: 4, single: 0, group: vec![1, 2, 3] });
        compute_neighbors(&mut input.sections, &input.criteria);
        let criteria = SatCriteria::from_input(&input).unwrap();
        for (times, expected) in [
            ([None, Some(1), None, None], 0),
            ([Some(0), None, Some(1), None], 0),
            ([Some(0), Some(1), Some(0), None], 1),
            ([Some(0), Some(1), None, Some(2)], 1),
            ([Some(0), Some(1), None, Some(0)], 0),
        ] {
            let mut schedule = Schedule::new(&input);
            let mut pins = PlacementPins::new();
            for (section, slot) in times.into_iter().enumerate() {
                pins.insert(section, (slot, None));
                if let Some(slot) = slot {
                    move_section(&input, &mut schedule, section, slot, &None);
                }
            }
            assert_eq!(schedule.score.levels[4], expected);
            let incremental = schedule.score;
            schedule.rescore(&input);
            assert_eq!(schedule.score.levels, incremental.levels);
            let prepared =
                PreparedCnf::new(&input, &criteria, &SatOpts::default(), &pins, &RestrictedRooms::new()).unwrap();
            for limit in 0..=expected {
                let mut budget = Score::new();
                budget.levels[4] = limit;
                let model = prepared.instance(&budget, 4).solve(KissatMode::Default).unwrap();
                assert_eq!(model.is_some(), limit == expected, "{times:?} at {limit}");
            }
        }
    }

    #[test]
    fn clustering_keeps_disjoint_curriculum_components_together() {
        // Original order interleaves two triangles and an isolated criterion.
        let domains = vec![vec![0, 1], vec![3, 4], vec![1, 2], vec![4, 5], vec![0, 2], vec![3, 5], vec![6]];
        let order = cluster_order(&domains);
        assert_eq!(order, vec![0, 2, 4, 1, 3, 5, 6]);
        assert!(cluster_order(&[]).is_empty());
    }

    #[test]
    fn clustering_preserves_section_runs_when_following_related_blocks() {
        let domains = vec![vec![0, 1], vec![0, 8], vec![3, 4], vec![3, 5], vec![1, 2], vec![1, 9]];
        assert_eq!(cluster_order(&domains), vec![0, 1, 4, 5, 2, 3]);
    }

    #[test]
    fn two_meeting_clashes_share_one_penalty_and_hallpass() {
        let mut input = roomless_input();
        for s in &mut input.sections {
            s.criteria.clear();
            s.neighbors.clear();
        }
        input.criteria.push(Criterion::OfferingConflict { priority: 3, first: vec![0, 1], second: vec![2, 3] });
        compute_neighbors(&mut input.sections, &input.criteria);
        let mut schedule = Schedule::new(&input);
        let times = [0, 1, 0, 1];
        for (section, time) in times.into_iter().enumerate() {
            move_section(&input, &mut schedule, section, time, &None);
        }
        assert_eq!(schedule.score.levels[3], 1);
        assert_eq!(schedule.penalties[0][0].get_sections(&input).len(), 4);
        let before = schedule.score;
        schedule.rescore(&input);
        assert_eq!(schedule.score.levels, before.levels);
        let log = move_section(&input, &mut schedule, 2, 2, &None);
        assert_eq!(schedule.score.levels[3], 1);
        assert_eq!(speculative_move_section(&input, &mut schedule, 3, 2, &None).levels[3], -1);
        revert_move(&input, &mut schedule, &log);
        assert_eq!(schedule.score.levels, before.levels);
        let criteria = SatCriteria::from_input(&input).unwrap();
        let prepared =
            PreparedCnf::new(&input, &criteria, &SatOpts::default(), &PlacementPins::new(), &RestrictedRooms::new())
                .unwrap();
        assert_eq!(prepared.hallpass_count(3), 1);
        for budget in [0, 1] {
            let mut limits = Score::new();
            limits.levels[3] = budget;
            let mut encoding = prepared.instance(&limits, 3);
            pin_times(&mut encoding, &times);
            assert_eq!(encoding.solve(KissatMode::Default).unwrap().is_some(), budget == 1);
        }
    }

    #[test]
    fn shared_component_cannot_conflict_with_itself() {
        let mut input = roomless_input();
        for s in &mut input.sections {
            s.criteria.clear();
            s.neighbors.clear();
        }
        input.criteria.push(Criterion::OfferingConflict { priority: 3, first: vec![0], second: vec![0] });
        compute_neighbors(&mut input.sections, &input.criteria);
        let mut schedule = Schedule::new(&input);
        move_section(&input, &mut schedule, 0, 0, &None);
        schedule.rescore(&input);
        assert_eq!(schedule.score.levels[3], 0);
        let criteria = SatCriteria::from_input(&input).unwrap();
        let prepared =
            PreparedCnf::new(&input, &criteria, &SatOpts::default(), &PlacementPins::new(), &RestrictedRooms::new())
                .unwrap();
        assert_eq!(prepared.hallpass_count(3), 0);
    }

    fn roomless_input() -> Input {
        let mut input = crate::shared_day_off_tests::input();
        input.criteria.clear();
        for section in &mut input.sections {
            section.rooms.clear();
        }
        input
    }

    fn pin_times(encoding: &mut Encoding, times: &[usize]) {
        for (section, &time) in times.iter().enumerate() {
            encoding.add_clause(vec![encoding.section_time_vars[&(section, time)]]);
        }
    }

    // Three one-hour classes. The middle class has four choices, producing
    // gaps of 90, 120, or 121 minutes or a 150-minute teaching cluster.
    fn interval_input() -> Input {
        let mut input = roomless_input();
        let days = Days::parse("M").unwrap();
        let starts = [0_u16, 150, 180, 181, 361, 363, 90];
        input.time_slots = starts
            .iter()
            .map(|&start| TimeSlot {
                name: start.to_string(),
                days,
                start_time: Time::new(start),
                duration: Duration::new(60),
            })
            .collect();
        input.time_slot_conflicts =
            starts.iter().map(|&a| starts.iter().map(|&b| a.abs_diff(b) < 60).collect()).collect();
        input.faculty.truncate(1);
        input.faculty[0].sections = vec![0, 1, 2];
        input.sections.truncate(3);
        for (index, (section, choices)) in
            input.sections.iter_mut().zip([&[0, 1][..], &[1, 2, 3, 6], &[3, 4, 5]]).enumerate()
        {
            section.time_slots =
                choices.iter().map(|&time_slot| TimeSlotWithOptionalPriority { time_slot, priority: None }).collect();
            section.faculty = vec![0];
            section.hard_conflicts = (0..3).filter(|&other| other != index).collect();
            section.criteria.clear();
            section.neighbors.clear();
        }

        let max_gap = Duration::new(50);
        for (priority, threshold) in [(25, 90), (25, 110), (15, 120)] {
            input.criteria.push(Criterion::OwnedFacultyPreference(FacultyPreference {
                faculty: 0,
                sections: vec![0, 1, 2],
                stated_priority: priority,
                priority,
                kind: FacultyPreferenceKind::GapTooLong {
                    days_to_check: days,
                    duration: Duration::new(threshold),
                    max_gap,
                },
            }));
        }
        for (priority, threshold) in [(30, 121), (20, 100)] {
            input.criteria.push(Criterion::OwnedFacultyPreference(FacultyPreference {
                faculty: 0,
                sections: vec![0, 1, 2],
                stated_priority: priority,
                priority,
                kind: FacultyPreferenceKind::GapTooShort {
                    days_to_check: days,
                    duration: Duration::new(threshold),
                    max_gap,
                },
            }));
        }
        for (priority, threshold) in [(22, 100), (12, 140)] {
            input.criteria.push(Criterion::OwnedFacultyPreference(FacultyPreference {
                faculty: 0,
                sections: vec![0, 1, 2],
                stated_priority: priority,
                priority,
                kind: FacultyPreferenceKind::ClusterTooLong {
                    days_to_check: days,
                    duration: Duration::new(threshold),
                    max_gap,
                },
            }));
        }
        group_interval_preferences(&mut input);
        compute_neighbors(&mut input.sections, &input.criteria);
        input
    }

    #[test]
    fn pinned_interval_budgets_match_each_priority() {
        let input = interval_input();
        let criteria = SatCriteria::from_input(&input).unwrap();
        let prepared =
            PreparedCnf::new(&input, &criteria, &SatOpts::default(), &PlacementPins::new(), &RestrictedRooms::new())
                .unwrap();
        assert_eq!(input.criteria.len(), 1);

        // Enumerate the complete legal placements and pin the same times in CNF.
        for a in [0, 1] {
            for b in [1, 2, 3, 6] {
                for c in [3, 4, 5] {
                    if input.time_slot_conflicts[a][b]
                        || input.time_slot_conflicts[a][c]
                        || input.time_slot_conflicts[b][c]
                    {
                        continue;
                    }
                    let times = [a, b, c];
                    let mut schedule = Schedule::new(&input);
                    for (section, time) in times.into_iter().enumerate() {
                        move_section(&input, &mut schedule, section, time, &None);
                    }
                    let incremental = schedule.score;
                    schedule.rescore(&input);
                    assert_eq!(incremental.levels, schedule.score.levels);
                    // Independent hand counts exercise equality, equal ranks, and multiplicity.
                    match times {
                        [0, 3, 5] => assert_eq!(schedule.score.levels[15], 2),
                        [0, 2, 4] => assert_eq!((schedule.score.levels[15], schedule.score.levels[25]), (1, 1)),
                        [0, 1, 4] => assert_eq!((schedule.score.levels[20], schedule.score.levels[25]), (1, 0)),
                        [0, 6, 4] => assert_eq!((schedule.score.levels[12], schedule.score.levels[22]), (1, 0)),
                        _ => {}
                    }
                    for priority in criteria.priorities() {
                        let count = schedule.score.levels[usize::from(priority)];
                        for budget in (count.saturating_sub(1).max(0))..=count {
                            let mut limits = schedule.score;
                            limits.levels[usize::from(priority)] = budget;
                            let mut encoding = prepared.instance(&limits, priority);
                            pin_times(&mut encoding, &times);
                            assert_eq!(
                                encoding.solve(KissatMode::Default).unwrap().is_some(),
                                budget == count,
                                "{times:?} priority {priority}, budget {budget}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn interval_displacement_and_undo_agree_with_full_rescore() {
        let input = interval_input();
        let mut schedule = Schedule::new(&input);
        for (section, time) in [0, 1, 4].into_iter().enumerate() {
            move_section(&input, &mut schedule, section, time, &None);
        }
        let before = schedule.score;
        let delta = speculative_move_section(&input, &mut schedule, 0, 1, &None);
        assert_eq!(schedule.score.levels, before.levels);
        let log = move_section(&input, &mut schedule, 0, 1, &None);
        assert!(!schedule.is_placed(1));
        let mut full = schedule.clone();
        full.rescore(&input);
        assert_eq!((before + delta).levels, full.score.levels);
        assert_eq!(schedule.score.levels, full.score.levels);
        revert_move(&input, &mut schedule, &log);
        assert_eq!(schedule.score.levels, before.levels);
        assert_eq!(schedule.placements[1].time_slot, Some(1));
    }

    #[test]
    fn containment_binds_both_patterns_and_the_room_in_both_encodings() {
        let mut input = roomless_input();
        input.partners = vec![Some(Partner { other: 1, short: true }), Some(Partner { other: 0, short: false })];
        for (i, section) in input.sections.iter_mut().take(2).enumerate() {
            section.rooms = (0..2).map(|room| RoomWithOptionalPriority { room, priority: None }).collect();
            section.room_shares = vec![(0, 1 - i), (1, 1 - i)];
        }
        input.time_slots[0].days = Days::parse("M").unwrap();
        input.time_slots[1].days = Days::parse("MW").unwrap();
        input.time_slots[1].start_time = input.time_slots[0].start_time;
        input.time_slots[1].duration = Duration::new(input.time_slots[0].duration.minutes + 20);
        input.time_slots[2].days = Days::parse("T").unwrap();
        for room_conflict_encoding in [RoomConflictEncoding::Proxy, RoomConflictEncoding::Direct] {
            let config = SatOpts { room_conflict_encoding, ..SatOpts::default() };
            let prepared =
                PreparedCnf::new(&input, &SatCriteria::new(), &config, &PlacementPins::new(), &RestrictedRooms::new())
                    .unwrap();
            for (a, b, room, ok) in [(0, 1, 0, true), (0, 1, 1, false), (0, 2, 0, false), (1, 0, 0, false)] {
                let mut encoding = prepared.instance(&Score::new(), 0);
                pin_times(&mut encoding, &[a, b]);
                encoding.add_clause(vec![encoding.section_room_vars[&(0, 0)]]);
                encoding.add_clause(vec![encoding.section_room_vars[&(1, room)]]);
                assert_eq!(encoding.solve(KissatMode::Default).unwrap().is_some(), ok);
            }
        }
    }

    #[test]
    fn room_encodings_agree_on_pinned_placements() {
        let mut input = roomless_input();
        for section in &mut input.sections[..2] {
            section.rooms = (0..2).map(|room| RoomWithOptionalPriority { room, priority: None }).collect();
        }
        // Slots 0 and 1 overlap even though they are distinct choices.
        input.time_slot_conflicts[0][1] = true;
        input.time_slot_conflicts[1][0] = true;
        let criteria = SatCriteria::new();
        for room_conflict_encoding in [RoomConflictEncoding::Proxy, RoomConflictEncoding::Direct] {
            let config = SatOpts { room_conflict_encoding, ..SatOpts::default() };
            let prepared =
                PreparedCnf::new(&input, &criteria, &config, &PlacementPins::new(), &RestrictedRooms::new()).unwrap();
            for (time_b, room_b, feasible) in [(0, 0, false), (1, 0, false), (2, 0, true), (1, 1, true)] {
                let mut encoding = prepared.instance(&Score::new(), 0);
                pin_times(&mut encoding, &[0, time_b]);
                encoding.add_clause(vec![encoding.section_room_vars[&(0, 0)]]);
                encoding.add_clause(vec![encoding.section_room_vars[&(1, room_b)]]);
                assert_eq!(encoding.solve(KissatMode::Default).unwrap().is_some(), feasible);
            }
        }
    }

    #[test]
    fn room_sharing_preserves_third_party_exclusions() {
        let mut input = roomless_input();
        for s in &mut input.sections {
            s.rooms = vec![RoomWithOptionalPriority { room: 0, priority: None }];
        }
        input.sections[0].room_shares.push((0, 1));
        input.sections[1].room_shares.push((0, 0));
        input.sections[3].reserves_room = false;
        for (a, b, allowed) in [(0, 1, true), (1, 0, true), (0, 2, false), (2, 1, false), (3, 2, true), (2, 3, true)] {
            let mut schedule = Schedule::new(&input);
            schedule.add_placement(a, 0, &Some(0), &mut Vec::new());
            assert_eq!(schedule.has_hard_conflict(&input, b, 0, &Some(0), &[a]).is_none(), allowed);
            for room_conflict_encoding in [RoomConflictEncoding::Proxy, RoomConflictEncoding::Direct] {
                let config = SatOpts { room_conflict_encoding, ..Default::default() };
                let pins = PlacementPins::from([(a, (Some(0), Some(0))), (b, (Some(0), Some(0)))]);
                let prepared =
                    PreparedCnf::new(&input, &SatCriteria::new(), &config, &pins, &RestrictedRooms::new()).unwrap();
                assert_eq!(prepared.instance(&Score::new(), 0).solve(KissatMode::Default).unwrap().is_some(), allowed);
            }
        }
    }

    #[test]
    fn block_room_overlap_agrees_in_search_and_both_sat_encodings() {
        let mut input = roomless_input();
        for (section, code) in input.sections.iter_mut().zip(["CS 1010-01A", "CS 1010-01B", "CS 1010-01", "CS 1010-02"])
        {
            section.name = code.into();
        }
        input.section_blocks = Input::derive_section_blocks(input.sections.iter().map(|section| section.name.as_str()));
        for section in &mut input.sections[..3] {
            section.rooms = vec![RoomWithOptionalPriority { room: 0, priority: None }];
        }
        let mut schedule = Schedule::new(&input);
        let mut undo = Vec::new();
        schedule.add_placement(0, 0, &Some(0), &mut undo);
        assert!(schedule.has_hard_conflict(&input, 1, 0, &Some(0), &[]).is_none());
        assert!(schedule.has_hard_conflict(&input, 2, 0, &Some(0), &[]).is_some());
        for room_conflict_encoding in [RoomConflictEncoding::Proxy, RoomConflictEncoding::Direct] {
            let config = SatOpts { room_conflict_encoding, ..SatOpts::default() };
            let criteria = SatCriteria::new();
            for (full_slot, feasible) in [(0, false), (1, true)] {
                let pins = PlacementPins::from([
                    (0, (Some(0), Some(0))),
                    (1, (Some(0), Some(0))),
                    (2, (Some(full_slot), Some(0))),
                ]);
                let prepared = PreparedCnf::new(&input, &criteria, &config, &pins, &RestrictedRooms::new()).unwrap();
                assert_eq!(prepared.instance(&Score::new(), 0).solve(KissatMode::Default).unwrap().is_some(), feasible);
            }
        }
    }

    #[test]
    fn block_preferences_charge_once_for_either_or_both_halves() {
        let mut input = roomless_input();
        input.section_blocks = vec![SectionBlock::A, SectionBlock::B, SectionBlock::Full, SectionBlock::Full];
        input.criteria.push(Criterion::OwnedFacultyPreference(FacultyPreference {
            faculty: 0,
            sections: vec![0, 1, 2],
            priority: 10,
            stated_priority: 10,
            kind: FacultyPreferenceKind::DaysOff { days_to_check: Days::parse("MT").unwrap(), desired: 1 },
        }));
        let criteria = SatCriteria::from_input(&input).unwrap();
        for (a, b, expected) in
            [(Some(0), Some(0), 0), (Some(0), Some(1), 1), (Some(1), Some(1), 1), (None, Some(0), 0)]
        {
            let mut schedule = Schedule::new(&input);
            for (section, slot) in [a, b, Some(0), None].into_iter().enumerate() {
                schedule.placements[section].time_slot = slot;
            }
            assert_eq!(input.criteria[0].check(&input, &schedule).len(), expected);
            let pins = PlacementPins::from([(0, (a, None)), (1, (b, None)), (2, (Some(0), None)), (3, (None, None))]);
            let prepared =
                PreparedCnf::new(&input, &criteria, &SatOpts::default(), &pins, &RestrictedRooms::new()).unwrap();
            assert_eq!(prepared.hallpass_count(10), expected);
            for limit in 0..=1 {
                let mut budget = Score::new();
                budget.levels[10] = limit;
                assert_eq!(
                    prepared.instance(&budget, 10).solve(KissatMode::Default).unwrap().is_some(),
                    limit >= expected as i16
                );
            }
        }
    }

    #[test]
    fn all_orders_preserve_budgets_and_exclude_future_priorities() {
        let input = roomless_input();
        let mut criteria = SatCriteria::new();
        for sections in [[0, 1], [1, 2], [0, 2]] {
            criteria.add_criterion(SatCriterion::Conflict { sections, priority: 1 });
        }
        criteria.add_criterion(SatCriterion::Conflict { sections: [0, 3], priority: 2 });
        for order in [TotalizerOrder::Default, TotalizerOrder::Shuffle, TotalizerOrder::Cluster] {
            let config = SatOpts { totalizer_order: order, shuffle_seed: 17, ..SatOpts::default() };
            let prepared =
                PreparedCnf::new(&input, &criteria, &config, &PlacementPins::new(), &RestrictedRooms::new()).unwrap();
            let original_clauses = prepared.template.clauses.clone();
            let repeated =
                PreparedCnf::new(&input, &criteria, &config, &PlacementPins::new(), &RestrictedRooms::new()).unwrap();
            assert_eq!(prepared.levels[1].hallpasses, repeated.levels[1].hallpasses);
            for pattern in 0..27 {
                let times = [pattern % 3, pattern / 3 % 3, pattern / 9, 0];
                let violations = usize::from(times[0] == times[1])
                    + usize::from(times[1] == times[2])
                    + usize::from(times[0] == times[2]);
                for allowed in 0..=3 {
                    let mut limits = Score::new();
                    limits.levels[1] = allowed;
                    let mut early = prepared.instance(&limits, 1);
                    assert!(early.problems.values().all(|(p, _)| *p <= 1));
                    pin_times(&mut early, &times);
                    assert_eq!(early.solve(KissatMode::Default).unwrap().is_some(), violations <= allowed as usize);

                    // The future conflict only becomes hard when its priority is selected.
                    let mut later = prepared.instance(&limits, 2);
                    pin_times(&mut later, &times);
                    assert_eq!(
                        later.solve(KissatMode::Default).unwrap().is_some(),
                        violations <= allowed as usize && times[0] != times[3]
                    );
                }
            }
            // Probe counters must never mutate the prepared clause prefix.
            assert_eq!(prepared.template.clauses, original_clauses);
        }
    }

    #[test]
    fn prepared_prefixes_keep_shared_faculty_day_links() {
        let input = roomless_input();
        let mut criteria = SatCriteria::new();
        criteria.add_criterion(SatCriterion::FacultyDaysOff {
            faculty: 0,
            days_to_check: Days::parse("MT").unwrap(),
            desired_days_off: 1,
            priority: 1,
        });
        criteria.add_criterion(SatCriterion::FacultySameDayOff {
            faculty: [0, 1],
            days_to_check: Days::parse("MT").unwrap(),
            priority: 2,
        });
        let prepared =
            PreparedCnf::new(&input, &criteria, &SatOpts::default(), &PlacementPins::new(), &RestrictedRooms::new())
                .unwrap();
        assert_eq!(prepared.template.faculty_day_vars.len(), 4);
        for (times, individual, shared) in
            [([0, 2, 0, 2], true, true), ([0, 2, 1, 2], true, false), ([0, 1, 0, 2], false, false)]
        {
            let mut early = prepared.instance(&Score::new(), 1);
            assert_eq!(early.faculty_day_vars.len(), 2);
            pin_times(&mut early, &times);
            assert_eq!(early.solve(KissatMode::Default).unwrap().is_some(), individual);
            let mut later = prepared.instance(&Score::new(), 2);
            pin_times(&mut later, &times);
            assert_eq!(later.solve(KissatMode::Default).unwrap().is_some(), individual && shared);
        }
    }

    #[test]
    fn ordered_totalizer_handles_counts_near_one_hundred() {
        for order in [TotalizerOrder::Default, TotalizerOrder::Shuffle, TotalizerOrder::Cluster] {
            for true_count in [97, 98, 99] {
                let mut encoding = Encoding::new();
                let mut inputs: Vec<_> = (0..160).map(|_| encoding.new_var()).collect();
                for (i, &var) in inputs.iter().enumerate() {
                    encoding.add_clause(vec![if i < true_count { var } else { -var }]);
                }
                match order {
                    TotalizerOrder::Default => (),
                    TotalizerOrder::Shuffle => fastrand::Rng::with_seed(9).shuffle(&mut inputs),
                    TotalizerOrder::Cluster => inputs.reverse(),
                }
                encoding.ordered_totalizer_at_most_k(&inputs, 98, None);
                assert_eq!(encoding.solve(KissatMode::Default).unwrap().is_some(), true_count <= 98);
            }
        }
    }
}
