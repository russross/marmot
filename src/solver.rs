#![allow(clippy::collapsible_if)]

use super::input::*;
use super::score::*;
use std::mem::take;

//
//
// Schedule data
// A single candidate schedule with section placements,
// records of scores associated with the schedule, etc.
// Includes placement log types and actions.
//
//

// the complete schedule and its score
#[derive(Clone)]
pub struct Schedule {
    pub placements: Vec<Placement>,
    pub room_placements: Vec<RoomPlacements>,
    pub penalties: Vec<Vec<Penalty>>,
    pub score: Score,
    pub optimum_score_prefix: Vec<ScoreLevel>,
}

// placement details of a single section
#[derive(Clone)]
pub struct Placement {
    pub time_slot: Option<usize>,
    pub room: Option<usize>,
    pub score: Score,
}

// to undo a move, undo the penalties in reverse order
// and restore all of the scores
pub struct PlacementLog {
    // all of the sections that were moved
    pub moves: Vec<PlacementLogEntry>,
    pub criteria: Vec<usize>,
}

// a single change to a section's placement
pub enum PlacementLogEntry {
    // this section was placed (displacing it will undo)
    Add { section: usize },

    // this section was displaced (placing it will undo)
    Remove { section: usize, time_slot: usize, room: Option<usize> },
}

#[derive(Clone)]
pub struct RoomPlacements {
    pub used_time_slots: Vec<TimeSlotPlacement>,
}

#[derive(Clone)]
pub struct TimeSlotPlacement {
    pub time_slot: usize,
    pub section: usize,
}

impl Schedule {
    pub fn new(input: &Input) -> Self {
        let mut schedule = Schedule {
            placements: vec![Placement { time_slot: None, room: None, score: Score::new() }; input.sections.len()],
            room_placements: vec![RoomPlacements { used_time_slots: Vec::new() }; input.rooms.len()],
            penalties: vec![Vec::new(); input.criteria.len()],
            score: Score::new(),
            optimum_score_prefix: Vec::new(),
        };
        schedule.rescore(input);
        schedule
    }

    /// Rebuild global and local scores from placements, independently of the
    /// reverse dependency index. Even an empty timetable can violate a rule.
    pub fn rescore(&mut self, input: &Input) {
        self.score = Score::new();
        for (index, placement) in self.placements.iter_mut().enumerate() {
            placement.score = Score::new();
            if placement.time_slot.is_none() && !input.is_contained(index) {
                placement.score += LEVEL_FOR_UNPLACED_SECTION;
                self.score += LEVEL_FOR_UNPLACED_SECTION;
            }
        }
        for (criterion, rule) in input.criteria.iter().enumerate() {
            let penalties = rule.check(input, self);
            self.record_penalties(criterion, rule, penalties);
        }
    }

    fn record_penalties(&mut self, criterion: usize, rule: &Criterion, penalties: Vec<Penalty>) {
        if !penalties.is_empty() {
            let mut delta = Score::new();
            for penalty in &penalties {
                delta += penalty.get_priority();
            }
            self.score += delta;
            for section in rule.placement_domain() {
                self.placements[section].score += delta;
            }
        }
        self.penalties[criterion] = penalties;
    }

    pub fn is_placed(&self, section: usize) -> bool {
        self.placements[section].time_slot.is_some()
    }

    // remove a section from its current room/time placement (if any)
    // this does not update scoring
    pub fn remove_placement(&mut self, section: usize, undo: &mut Vec<PlacementLogEntry>) {
        if let Some(time_slot) = take(&mut self.placements[section].time_slot) {
            // does it have a room?
            let room = if let Some(room) = take(&mut self.placements[section].room) {
                // remove it from room_placements
                self.room_placements[room]
                    .used_time_slots
                    .retain(|TimeSlotPlacement { section: elt, .. }| *elt != section);
                Some(room)
            } else {
                None
            };

            undo.push(PlacementLogEntry::Remove { section, time_slot, room });
        }
    }

    pub fn add_placement(
        &mut self,
        section: usize,
        time_slot: usize,
        maybe_room: &Option<usize>,
        undo: &mut Vec<PlacementLogEntry>,
    ) {
        let placement = &mut self.placements[section];
        assert!(placement.time_slot.is_none() && placement.room.is_none(), "add_placement: already placed");
        placement.time_slot = Some(time_slot);
        if let &Some(room) = maybe_room {
            self.room_placements[room].used_time_slots.push(TimeSlotPlacement { section, time_slot });
        }
        placement.room = *maybe_room;

        undo.push(PlacementLogEntry::Add { section });
    }

    pub fn displace_conflicts(
        &mut self,
        input: &Input,
        section: usize,
        time_slot: usize,
        maybe_room: &Option<usize>,
        undo: &mut Vec<PlacementLogEntry>,
    ) {
        let mut evictees = Vec::new();

        // check for hard conflicts in overlapping time slots
        for &hard_conflict in &input.sections[section].hard_conflicts {
            if let &Some(other_time_slot) = &self.placements[hard_conflict].time_slot {
                if input.meetings_overlap(section, time_slot, hard_conflict, other_time_slot) {
                    evictees.push(hard_conflict);
                }
            }
        }

        // check if the room is already occupied
        if let &Some(room) = maybe_room {
            for &TimeSlotPlacement { time_slot: other_time_slot, section: room_conflict } in
                &self.room_placements[room].used_time_slots
            {
                if input.room_exclusive(room, section, room_conflict)
                    && input.meetings_overlap(section, time_slot, room_conflict, other_time_slot)
                {
                    evictees.push(room_conflict);
                }
            }
        }

        evictees.sort_unstable();
        evictees.dedup();
        for elt in evictees {
            self.remove_placement(elt, undo);
            if let Some(p) = input.partner(elt) {
                self.remove_placement(p.other, undo);
            }
        }
    }

    // returns values
    //   Some((time_based, taboo)):
    //   - time_based applies to protected conflicts first, then to movable conflicts
    //   - taboo indicates one or more of the conflicts were sections in the taboo list
    //   None:
    //   - no hard conflicts
    pub fn has_hard_conflict(
        &self,
        input: &Input,
        section: usize,
        time: impl Into<TimeChoice>,
        room: &Option<usize>,
        taboo: &[usize],
    ) -> Option<(bool, bool)> {
        let time = time.into();
        let first = self.component_conflict(input, section, time.slot, room, taboo);
        let Some(p) = input.partner(section) else { return first };
        if taboo.contains(&p.other) {
            return Some((true, true));
        }
        let second = self.component_conflict(input, p.other, time.paired.unwrap(), room, taboo);
        first.into_iter().chain(second).max_by_key(|&(time, protected)| (protected, time))
    }

    fn component_conflict(
        &self,
        input: &Input,
        section: usize,
        time_slot: usize,
        maybe_room: &Option<usize>,
        taboo: &[usize],
    ) -> Option<(bool, bool)> {
        let mut found = false;
        let mut time_based = false;

        // check for hard conflicts in overlapping time slots
        for &hard_conflict in &input.sections[section].hard_conflicts {
            if let &Some(other_time_slot) = &self.placements[hard_conflict].time_slot {
                if input.meetings_overlap(section, time_slot, hard_conflict, other_time_slot) {
                    found = true;
                    time_based = true;
                    if taboo.contains(&hard_conflict)
                        || input.partner(hard_conflict).is_some_and(|p| taboo.contains(&p.other))
                    {
                        return Some((true, true));
                    }
                }
            }
        }

        // check if the room is already occupied
        if let &Some(room) = maybe_room {
            for &TimeSlotPlacement { time_slot: other_time_slot, section: hard_conflict } in
                &self.room_placements[room].used_time_slots
            {
                if input.room_exclusive(room, section, hard_conflict)
                    && input.meetings_overlap(section, time_slot, hard_conflict, other_time_slot)
                {
                    found = true;
                    if taboo.contains(&hard_conflict)
                        || input.partner(hard_conflict).is_some_and(|p| taboo.contains(&p.other))
                    {
                        return Some((false, true));
                    }
                }
            }
        }

        found.then_some((time_based, false))
    }

    pub fn first_non_optimum_priority(&self) -> u8 {
        for (i, &target) in self.optimum_score_prefix.iter().enumerate() {
            if self.score.levels[i] > target {
                return i as u8;
            }
        }
        self.optimum_score_prefix.len() as u8
    }
}

// move a section:
// *   remove it from its old placement if applicable
// *   displace any sections with hard conflicts in the new location
// *   place the section in its new home
// *   record the steps taken
// *   update the score based on the move
//
// returns a log with enough information to revert the move
fn move_activity(
    input: &Input,
    schedule: &mut Schedule,
    section: usize,
    time: TimeChoice,
    room: &Option<usize>,
) -> Vec<PlacementLogEntry> {
    let mut moves = Vec::new();
    let pair = input.partner(section);
    schedule.remove_placement(section, &mut moves);
    if let Some(p) = pair {
        schedule.remove_placement(p.other, &mut moves);
    }
    schedule.displace_conflicts(input, section, time.slot, room, &mut moves);
    if let Some(p) = pair {
        let other = time.paired.expect("complete joined time choice");
        schedule.displace_conflicts(input, p.other, other, room, &mut moves);
        schedule.add_placement(p.other, other, room, &mut moves);
    }
    schedule.add_placement(section, time.slot, room, &mut moves);
    moves
}

pub fn move_section(
    input: &Input,
    schedule: &mut Schedule,
    section: usize,
    time_slot: impl Into<TimeChoice>,
    maybe_room: &Option<usize>,
) -> PlacementLog {
    // note: we leave unplaced section penalties in place and use them
    // to track which sections were placed before we started moving

    // perform the moves without any scoring updates
    let moves = move_activity(input, schedule, section, time_slot.into(), maybe_room);

    // gather list of sections moved
    let sections_moved = get_sections_from_log_entry_list(&moves);

    // find all criteria affecting the neighborhood
    let criteria = get_criteria_affecting_sections(input, &sections_moved);

    // clear penalty records for the the affected criteria
    // and the affected sections
    clear_penalties_for_criteria(input, schedule, &criteria);
    reset_scores_for_sections(input, schedule, &sections_moved);

    // compute the new penalties and update all affected sections
    compute_penalties_for_criteria(input, schedule, &criteria);

    PlacementLog { moves, criteria }
}

pub fn revert_move(input: &Input, schedule: &mut Schedule, log: &PlacementLog) {
    // the section placement functions want to record their moves,
    // but we will just throw it away afterward
    let mut dev_null = Vec::new();

    // gather list of sections moved
    let sections_moved = get_sections_from_log_entry_list(&log.moves);

    // perform the moves without any scoring updates
    for entry in log.moves.iter().rev() {
        match entry {
            PlacementLogEntry::Add { section } => {
                schedule.remove_placement(*section, &mut dev_null);
            }
            PlacementLogEntry::Remove { section, time_slot, room } => {
                schedule.add_placement(*section, *time_slot, room, &mut dev_null);
            }
        }
    }

    // find all criteria affecting the neighborhood
    //let criteria = get_criteria_affecting_sections(input, &sections_moved);

    // clear penalty records for the the affected criteria
    // and the affected sections
    clear_penalties_for_criteria(input, schedule, &log.criteria);
    reset_scores_for_sections(input, schedule, &sections_moved);

    // compute the new penalties and update all affected sections
    compute_penalties_for_criteria(input, schedule, &log.criteria);
}

// calculate the score delta that would happen if this move was applied
pub fn speculative_move_section(
    input: &Input,
    schedule: &mut Schedule,
    section: usize,
    time_slot: impl Into<TimeChoice>,
    maybe_room: &Option<usize>,
) -> Score {
    // move the sections, which does not update scoring
    let moves = move_activity(input, schedule, section, time_slot.into(), maybe_room);

    // gather list of sections moved
    let sections_moved = get_sections_from_log_entry_list(&moves);

    // find all criteria affecting the neighborhood
    let criteria = get_criteria_affecting_sections(input, &sections_moved);

    // calculate the score delta
    let mut delta = Score::new();
    for criterion in criteria {
        // subtract the old penalties
        for penalty in &schedule.penalties[criterion] {
            delta -= penalty.get_priority();
        }

        // add the new penalties
        for penalty in input.criteria[criterion].check(input, schedule) {
            delta += penalty.get_priority();
        }
    }

    // update unplaced section score
    for section in sections_moved {
        if input.is_contained(section) {
            continue;
        }
        // if it was unplaced before, clear that from delta
        if !schedule.placements[section].score.is_placed() {
            delta -= LEVEL_FOR_UNPLACED_SECTION;
        }

        // if it is unplaced now, add that to the delta
        if !schedule.is_placed(section) {
            delta += LEVEL_FOR_UNPLACED_SECTION;
        }
    }

    // move the sections back
    let mut dev_null = Vec::new();
    for entry in moves.iter().rev() {
        match entry {
            PlacementLogEntry::Add { section } => {
                schedule.remove_placement(*section, &mut dev_null);
            }
            PlacementLogEntry::Remove { section, time_slot, room } => {
                schedule.add_placement(*section, *time_slot, room, &mut dev_null);
            }
        }
    }

    delta
}

fn get_sections_from_log_entry_list(list: &Vec<PlacementLogEntry>) -> Vec<usize> {
    let mut sections = Vec::new();
    for entry in list {
        match *entry {
            PlacementLogEntry::Add { section } => sections.push(section),
            PlacementLogEntry::Remove { section, .. } => sections.push(section),
        }
    }
    sections.sort_unstable();
    sections.dedup();
    sections
}

fn get_criteria_affecting_sections(input: &Input, sections: &[usize]) -> Vec<usize> {
    let mut criteria = Vec::new();
    for &section in sections {
        criteria.extend_from_slice(&input.sections[section].criteria);
    }
    criteria.sort_unstable();
    criteria.dedup();
    criteria
}

fn clear_penalties_for_criteria(input: &Input, schedule: &mut Schedule, criteria: &[usize]) {
    for &criterion in criteria {
        let penalties = take(&mut schedule.penalties[criterion]);
        if penalties.is_empty() {
            continue;
        }

        // merge the scores
        let mut delta = Score::new();
        for penalty in penalties {
            delta += penalty.get_priority();
        }

        // withdraw it from the global score
        schedule.score -= delta;

        // and from all affected sections
        // (including unplaced sections)
        for section in input.criteria[criterion].placement_domain() {
            schedule.placements[section].score -= delta;
        }
    }
}

fn reset_scores_for_sections(input: &Input, schedule: &mut Schedule, sections: &[usize]) {
    for &section in sections {
        if input.is_contained(section) {
            continue;
        }
        // if it was unplaced before, clear that from global and local score
        if !schedule.placements[section].score.is_placed() {
            schedule.score -= LEVEL_FOR_UNPLACED_SECTION;
            schedule.placements[section].score -= LEVEL_FOR_UNPLACED_SECTION;
        }

        // section scores should now be zero
        assert!(schedule.placements[section].score.is_zero());

        // if it is unplaced now, add that to both scores
        if !schedule.is_placed(section) {
            schedule.score += LEVEL_FOR_UNPLACED_SECTION;
            schedule.placements[section].score += LEVEL_FOR_UNPLACED_SECTION;
        }
    }
}

fn compute_penalties_for_criteria(input: &Input, schedule: &mut Schedule, criteria: &[usize]) {
    for &criterion in criteria {
        assert!(schedule.penalties[criterion].is_empty());

        let penalties = input.criteria[criterion].check(input, schedule);
        schedule.record_penalties(criterion, &input.criteria[criterion], penalties);
    }
}

#[cfg(test)]
mod shared_day_off_tests {
    use super::*;
    use crate::shared_day_off_tests::input;

    #[test]
    fn moving_either_partner_and_undoing_matches_full_scoring() {
        let input = input();
        let mut schedule = Schedule::new(&input);
        for (section, time) in [0, 2, 0, 2].into_iter().enumerate() {
            move_section(&input, &mut schedule, section, time, &None);
        }
        assert!(schedule.score.is_zero());
        for section in [0, 2] {
            let before = schedule.score;
            let delta = speculative_move_section(&input, &mut schedule, section, 1, &None);
            assert!(schedule.score == before);
            let log = move_section(&input, &mut schedule, section, 1, &None);
            assert!(schedule.score == before + delta);
            let full = input
                .criteria
                .iter()
                .flat_map(|c| c.check(&input, &schedule))
                .fold(Score::new(), |score, penalty| score + penalty.get_priority());
            assert!(schedule.score == full);
            assert_eq!(schedule.score.levels[21], 1);
            revert_move(&input, &mut schedule, &log);
            assert!(schedule.score == before);
            assert_eq!(schedule.placements[section].time_slot, Some(0));
        }
    }
}
