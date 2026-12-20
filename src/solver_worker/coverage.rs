//! Explain one partial timetable using the same move and undo as search.
use crate::input::Input;
use crate::sat_solver::PlacementPins;
use crate::score::Penalty;
use crate::solver::{PlacementLogEntry, Schedule, move_section, revert_move};
use crate::wire::{CoverageReport, Displacement, FixedAbsence, MeetingChoice, Omission, PlacementTrial, RequiredMatch};

pub(super) fn diagnose(input: &Input, schedule: &mut Schedule, pins: &PlacementPins, optimal: bool) -> CoverageReport {
    let mut report = CoverageReport { optimal, ..Default::default() };
    let name = |i: usize| input.sections[i].name.clone();
    let room_name = |room: usize| input.rooms[room].name.clone();
    for (i, section) in input.sections.iter().enumerate() {
        if input.is_contained(i) {
            continue;
        }
        report.total += 1;
        if schedule.is_placed(i) {
            report.placed += 1;
            continue;
        }
        if pins.contains_key(&i) || section.time_slots.is_empty() {
            report.fixed_absences.push(FixedAbsence { section: name(i), reason: String::new() });
            continue;
        }
        let mut omitted = Omission { section: name(i), ..Default::default() };
        let mut rooms = Vec::new();
        if section.rooms.is_empty() {
            rooms.push(None);
        }
        for option in &section.rooms {
            if input.restricted_rooms.contains_key(&(i, option.room)) {
                omitted.restricted_rooms.push(room_name(option.room));
            }
            rooms.push(Some(option.room));
        }
        for slot in input.choices(i) {
            for &room in &rooms {
                if !input.allows_choice(i, slot, room) {
                    continue;
                }
                let log = move_section(input, schedule, i, slot, &room);
                let mut trial = PlacementTrial::default();
                for entry in &log.moves {
                    if let &PlacementLogEntry::Remove { section: other, time_slot, room: prior } = entry {
                        let mut reasons = Vec::new();
                        if let Some(shared) = prior.filter(|&r| prior == room && input.room_exclusive(r, i, other)) {
                            reasons.push(format!("Same room: {}", room_name(shared)));
                        }
                        trial.displaced.push(Displacement {
                            section: name(other),
                            slot: input.time_slots[time_slot].name.clone(),
                            room: prior.map(room_name),
                            fixed: pins.contains_key(&other),
                            reasons,
                        });
                    }
                }
                for &index in &log.criteria {
                    for penalty in &schedule.penalties[index] {
                        if let Penalty::AntiConflict { priority: 0, single, group } = penalty {
                            trial.required_matches.push(RequiredMatch {
                                source: name(*single),
                                targets: group
                                    .iter()
                                    .copied()
                                    .filter(|&t| input.block(*single).overlaps(input.block(t)))
                                    .map(name)
                                    .collect(),
                            });
                        }
                    }
                }
                revert_move(input, schedule, &log);
                let option =
                    MeetingChoice { slot: input.time_slots[slot.slot].name.clone(), room: room.map(room_name) };
                if let Some(group) = omitted
                    .trials
                    .iter_mut()
                    .find(|g| g.displaced == trial.displaced && g.required_matches == trial.required_matches)
                {
                    group.options.push(option);
                } else {
                    trial.options.push(option);
                    omitted.trials.push(trial);
                }
            }
        }
        report.omissions.push(omitted);
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::SatOpts;
    use crate::sat_solver::{RestrictedRooms, maximize_coverage};
    use crate::score::Criterion;
    use crate::shared_day_off_tests;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn simple_input() -> Input {
        let mut input = shared_day_off_tests::input();
        input.criteria.clear();
        input.faculty.clear();
        for s in &mut input.sections {
            s.criteria.clear();
            s.faculty.clear();
            s.time_slots.truncate(1);
            s.rooms.truncate(1);
        }
        input
    }

    #[test]
    fn coverage_proves_the_minimum_without_counting_fixed_absences_in_probes() {
        let mut input = simple_input();
        input.sections.resize(7, input.sections[0].clone());
        for (index, section) in input.sections.iter_mut().enumerate() {
            section.name = format!("S{index}");
            section.neighbors.clear();
        }
        input.sections[6].time_slots.clear();
        let pins = PlacementPins::from([(5, (None, None))]);
        let bounds = RefCell::new(Vec::new());
        let mut checkpoints = Vec::new();
        maximize_coverage(
            &SatOpts::default(),
            &input,
            &pins,
            &RestrictedRooms::new(),
            &AtomicBool::new(false),
            &|probe| bounds.borrow_mut().push(probe.hallpasses),
            |schedule, optimal| {
                let report = diagnose(&input, schedule, &pins, optimal);
                assert_eq!((report.placed, report.total), (1, 7));
                assert_eq!(report.fixed_absences.len(), 2);
                assert_eq!(report.omissions.len(), 4);
                assert_eq!(schedule.score.unplaced(), 6);
                assert_eq!(schedule.room_placements[0].used_time_slots.len(), 1);
                assert!(schedule.placements.iter().all(|p| p.time_slot.is_some() == p.room.is_some()));
                checkpoints.push(report.optimal);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(bounds.into_inner(), [1, 2, 4, 3]);
        assert_eq!(checkpoints, [false, true]);
    }

    #[test]
    fn interrupted_coverage_keeps_unproven_checkpoint() {
        let mut input = simple_input();
        let mut extra = input.sections[0].clone();
        extra.name = "extra".into();
        input.sections.push(extra);
        // Five meetings compete for one room. Bounds 1 and 2 fail.
        // A stop after finding four omissions prevents ruling out three.
        let stop = AtomicBool::new(false);
        let mut saved = None;
        let result = maximize_coverage(
            &SatOpts::default(),
            &input,
            &PlacementPins::new(),
            &RestrictedRooms::new(),
            &stop,
            &|_| {},
            |schedule, optimal| {
                saved = Some(diagnose(&input, schedule, &PlacementPins::new(), optimal));
                stop.store(true, Ordering::Relaxed);
                Ok(())
            },
        );
        assert!(result.is_err());
        let report = saved.unwrap();
        assert_eq!((report.placed, report.omissions.len(), report.optimal), (1, 4, false));
    }

    #[test]
    fn pinned_blocker_and_matching_rule_survive_trial_undo() {
        let mut input = simple_input();
        input.sections[1].time_slots[0].time_slot = 1;
        input.sections[1].rooms.clear();
        input.sections[2].rooms.clear();
        input.sections[3].rooms.clear();
        input.sections[3].time_slots.clear();
        input.criteria.push(Criterion::AntiConflict { priority: 0, single: 2, group: vec![1] });
        input.sections[1].criteria.push(0);
        input.sections[2].criteria.push(0);
        let pins = PlacementPins::from([(0, (Some(0), Some(0))), (2, (Some(0), None)), (3, (None, None))]);
        let mut checked = false;
        let mut extra = input.sections[0].clone();
        extra.name = "extra".into();
        input.sections.push(extra);
        maximize_coverage(
            &SatOpts::default(),
            &input,
            &pins,
            &RestrictedRooms::new(),
            &AtomicBool::new(false),
            &|_| {},
            |schedule, optimal| {
                let score = schedule.score;
                let report = diagnose(&input, schedule, &pins, optimal);
                assert_eq!(report.fixed_absences.len(), 1);
                assert_eq!(report.omissions.len(), 2);
                let trial = &report.omissions[0].trials[0];
                assert_eq!(trial.options[0].room, None);
                assert_eq!(trial.required_matches[0].source, "S2");
                let other = &report.omissions[1].trials[0].displaced[0];
                assert!(other.fixed);
                assert_eq!(other.section, "S0");
                assert_eq!(schedule.placements[0].room, Some(0));
                assert_eq!(schedule.placements[4].room, None);
                schedule.rescore(&input);
                assert_eq!(score.levels, schedule.score.levels);
                checked = optimal;
                Ok(())
            },
        )
        .unwrap();
        assert!(checked);
    }
}
