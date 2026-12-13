#![allow(clippy::collapsible_if)]

use crate::input::*;
use crate::print::{commas, ms_to_string, sec_to_string};
use crate::score::*;
use crate::search_options::GenOpts;
use crate::solver::*;
use std::cmp::{max, min};
use std::io::Write;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

pub fn solve(
    config: &GenOpts,
    input: &Input,
    schedule: &mut Schedule,
    seconds: u64,
    save: impl FnMut(&Schedule, &str) -> crate::error::Result<()>,
) -> Schedule {
    solve_interruptible(config, input, schedule, seconds, None, save)
}

pub fn solve_interruptible(
    config: &GenOpts,
    input: &Input,
    schedule: &mut Schedule,
    seconds: u64,
    stop: Option<Arc<AtomicBool>>,
    save: impl FnMut(&Schedule, &str) -> crate::error::Result<()>,
) -> Schedule {
    solve_scoped(config, input, schedule, seconds, stop, &[], save)
}

pub(crate) fn solve_scoped(
    config: &GenOpts,
    input: &Input,
    schedule: &mut Schedule,
    seconds: u64,
    stop: Option<Arc<AtomicBool>>,
    pins: &[usize],
    mut save: impl FnMut(&Schedule, &str) -> crate::error::Result<()>,
) -> Schedule {
    let mut best = schedule.clone();
    let mut walk = Walk::with_pins(best.score, stop, pins);
    let mut bias = config.bias_min;
    let mut bias_delta = config.bias_step;

    let start = Instant::now();
    let mut last_seconds = 0;

    // one big step per iteration
    while !walk.stopped() {
        // check if we need to report and adjust the bias
        let elapsed = start.elapsed().as_secs();
        if elapsed != last_seconds {
            last_seconds = elapsed;

            // time for an update?
            if elapsed.is_multiple_of(config.update_seconds) {
                println!(
                    "{}: best {}, home {}, bias {}, ranged [{},{}] steps away from home since last report",
                    sec_to_string(elapsed),
                    best.score,
                    walk.best_score_since_rehome,
                    bias,
                    commas(walk.min_distance_this_interval),
                    commas(walk.max_distance_this_interval),
                );

                // update per-interval stats
                walk.max_distance_this_interval = walk.distance();
                walk.min_distance_this_interval = walk.distance();
            }
            if elapsed >= seconds {
                break;
            }

            // update bias
            bias += bias_delta;
            if bias <= config.bias_min || bias >= config.bias_max {
                bias_delta = -bias_delta;
            }
        }

        // random walk: back up or move forward one big step
        // add bias to stepping backward if we have unplaced sections
        let roll = fastrand::f64() * 100.0;
        if walk.distance() == 0 || roll < 50.0 + bias {
            // make one big step forward
            if !walk.step_forward(input, schedule) {
                // unrecoverable failure?
                if schedule.score.is_zero() {
                    println!("perfect score found, quitting search");
                    break;
                } else if walk.distance() == 0 {
                    println!("cannot go forward or backward, giving up");
                    break;
                }

                // fall back
                let pre_distance = walk.distance();
                walk.fall_back(input, schedule);
                let post_distance = walk.distance();
                println!(
                    "random walk hit a wall, falling back from {} to {} steps from home",
                    commas(pre_distance),
                    commas(post_distance)
                );

                // time to rehome?
                let since_rehome = walk.time_of_rehome.elapsed().as_secs();
                if walk.best_score_since_rehome == best.score && since_rehome >= config.rehome_global_seconds
                    || walk.best_score_since_rehome != best.score && since_rehome >= config.rehome_local_seconds
                {
                    if config.fallback {
                        println!("no improvement for {} seconds, rehoming", commas(since_rehome));
                    } else {
                        println!(
                            "no improvement for {} seconds, running warmup for {}",
                            commas(since_rehome),
                            sec_to_string(config.warmup_seconds)
                        );
                        if let Some(new_schedule) =
                            warmup_scoped(input, config.warmup_seconds, walk.stop.as_deref(), pins, Some(schedule))
                        {
                            *schedule = new_schedule;
                        } else {
                            println!("failed to generate a schedule in the warmup stage, rehoming to fallback instead");
                        };
                    }
                    walk.rehome(schedule.score);
                    bias = config.bias_min;
                    bias_delta = config.bias_step;
                } else if bias_delta > 0.0 && bias > config.bias_min {
                    bias_delta = -bias_delta;
                }
            }

            if schedule.score < best.score {
                if config.dfs_depth == 0 {
                    println!("new best found {} steps from home", commas(walk.distance()));
                } else {
                    print!("new best found {} steps from home", commas(walk.distance()));
                    walk.try_dfs(input, schedule, config.dfs_depth, true);
                }
                best = schedule.clone();
                walk.rehome(schedule.score);
                bias = config.bias_min;
                bias_delta = config.bias_step;
                let msg = format!(
                    "found with random walk after {} seconds, {} big steps, and {} little steps",
                    commas(start.elapsed().as_secs()),
                    commas(walk.big_step_count),
                    commas(walk.little_step_count)
                );
                if let Err(error) = save(schedule, &msg) {
                    println!("quitting due to checkpoint error: {error}");
                    return best;
                }
            } else if schedule.score < walk.best_score_since_rehome {
                if config.dfs_depth == 0 {
                    println!("new local best found {} steps from home", commas(walk.distance()));
                } else {
                    print!("new local best found {} steps from home", commas(walk.distance()));
                    walk.try_dfs(input, schedule, config.dfs_depth, true);
                }
                walk.rehome(schedule.score);
                bias = config.bias_min;
                bias_delta = config.bias_step;
            }
        } else {
            walk.step_back(input, schedule);
        }
        if let Err(error) = save(schedule, "") {
            println!("quitting due to checkpoint error: {error}");
            return best;
        }
    }
    println!(
        "took {} big steps, average of {:.1} little steps each",
        commas(walk.big_step_count),
        walk.little_step_count as f64 / walk.big_step_count.max(1) as f64
    );

    best
}

pub struct Walk {
    pinned_count: usize,
    stop: Option<Arc<AtomicBool>>,
    pub taboo: Vec<usize>,
    pub step_log: Vec<PlacementLog>,
    pub big_step_size: Vec<usize>,

    pub max_distance_this_interval: usize,
    pub min_distance_this_interval: usize,

    pub best_score_since_rehome: Score,
    pub time_of_rehome: Instant,

    pub big_step_count: usize,
    pub little_step_count: usize,
}

impl Walk {
    pub fn new(score: Score) -> Self {
        Self::with_stop(score, None)
    }

    pub fn with_stop(score: Score, stop: Option<Arc<AtomicBool>>) -> Self {
        Self::with_pins(score, stop, &[])
    }

    pub(crate) fn with_pins(score: Score, stop: Option<Arc<AtomicBool>>, pins: &[usize]) -> Self {
        Walk {
            pinned_count: pins.len(),
            stop,
            taboo: pins.to_vec(),
            step_log: Vec::new(),
            big_step_size: Vec::new(),

            max_distance_this_interval: 0,
            min_distance_this_interval: 0,

            best_score_since_rehome: score,
            time_of_rehome: Instant::now(),

            big_step_count: 0,
            little_step_count: 0,
        }
    }

    fn stopped(&self) -> bool {
        self.stop.as_deref().is_some_and(|stop| stop.load(Ordering::Relaxed))
    }

    pub fn distance(&self) -> usize {
        self.big_step_size.len()
    }

    pub fn rehome(&mut self, score: Score) {
        self.taboo.truncate(self.pinned_count);
        self.step_log.clear();
        self.big_step_size.clear();

        self.max_distance_this_interval = 0;
        self.min_distance_this_interval = 0;

        self.best_score_since_rehome = score;
        self.time_of_rehome = Instant::now();
    }

    pub fn step_forward(&mut self, input: &Input, schedule: &mut Schedule) -> bool {
        let pre_steps = self.step_log.len();

        if !step_down(input, schedule, self) {
            return false;
        }

        climb(input, schedule, &mut self.step_log, &self.taboo);
        let new_steps = self.step_log.len() - pre_steps;

        self.big_step_size.push(new_steps);
        self.max_distance_this_interval = max(self.max_distance_this_interval, self.distance());

        self.little_step_count += new_steps;
        self.big_step_count += 1;

        true
    }

    pub fn try_dfs(&mut self, input: &Input, schedule: &mut Schedule, depth: usize, repeat: bool) {
        let start = Instant::now();
        let pre_steps = self.step_log.len();
        let mut post_steps = pre_steps;
        while !self.stopped() {
            print!(".");
            _ = std::io::stdout().flush();
            depth_first_search(input, schedule, self, depth);
            let latest = self.step_log.len();
            if latest == post_steps {
                break;
            }
            post_steps = latest;
            if !repeat {
                break;
            }
        }
        let elapsed = start.elapsed().as_millis();
        let new_steps = post_steps - pre_steps;

        if new_steps > 0 {
            if !self.big_step_size.is_empty() {
                // consider any steps taken as part of the previous big step
                *self.big_step_size.last_mut().unwrap() += new_steps;
                self.little_step_count += new_steps;
            }
            println!(" dfs improved in {} steps in {}", new_steps, ms_to_string(elapsed));
        } else {
            println!(" dfs attempt took {}", ms_to_string(elapsed));
        }
    }

    pub fn step_back(&mut self, input: &Input, schedule: &mut Schedule) {
        for _ in 0..self.big_step_size.pop().unwrap() {
            revert_move(input, schedule, &self.step_log.pop().unwrap());
        }
        self.taboo.pop();
        self.min_distance_this_interval = min(self.min_distance_this_interval, self.distance());
    }

    pub fn fall_back(&mut self, input: &Input, schedule: &mut Schedule) {
        for _ in self.big_step_size.len() / 4..self.big_step_size.len() {
            self.step_back(input, schedule);
        }
    }
}

fn rooms_adapter(rooms: &[RoomWithOptionalPriority]) -> Vec<Option<usize>> {
    if rooms.is_empty() {
        vec![None]
    } else {
        rooms.iter().map(|&RoomWithOptionalPriority { room, .. }| Some(room)).collect()
    }
}

pub fn warmup(input: &Input, seconds: u64) -> Option<Schedule> {
    warmup_interruptible(input, seconds, None)
}

pub fn warmup_interruptible(input: &Input, seconds: u64, stop: Option<&AtomicBool>) -> Option<Schedule> {
    warmup_scoped(input, seconds, stop, &[], None)
}

pub(crate) fn warmup_scoped(
    input: &Input,
    seconds: u64,
    stop: Option<&AtomicBool>,
    pins: &[usize],
    baseline: Option<&Schedule>,
) -> Option<Schedule> {
    let stopped = || stop.is_some_and(|flag| flag.load(Ordering::Relaxed));
    let start = Instant::now();
    let mut best = None;
    let mut best_pre_climb_score = None;
    let mut count = 0;
    let mut start_schedule = Schedule::new(input);
    if let Some(baseline) = baseline {
        for &section in pins {
            let placement = &baseline.placements[section];
            if let Some(time) = placement.time_slot {
                move_section(input, &mut start_schedule, section, time, &placement.room);
            }
        }
    }
    while !stopped() && start.elapsed().as_secs() < seconds {
        count += 1;
        let mut schedule = start_schedule.clone();
        while !stopped() && schedule.score.unplaced() > 0 {
            // find the most-constrained section
            // and the number of room/time combos available to it
            let mut most_constrained = (None, None);
            for section in 0..schedule.placements.len() {
                // only examine unplaced sections
                if schedule.placements[section].time_slot.is_some() || pins.contains(&section) {
                    continue;
                }

                // find the number of placement options for this section
                let mut count = 0;
                'time_loop: for &TimeSlotWithOptionalPriority { time_slot, .. } in &input.sections[section].time_slots {
                    for maybe_room in &rooms_adapter(&input.sections[section].rooms) {
                        if !input.allows_destination(section, time_slot, *maybe_room) {
                            continue;
                        }
                        match schedule.has_hard_conflict(input, section, time_slot, maybe_room, pins) {
                            Some((true, _)) => continue 'time_loop,
                            Some(_) => continue,
                            None => count += 1,
                        }
                    }
                }

                // if this section cannot be placed, skip it
                if count == 0 {
                    continue;
                }

                // is this the most constrained section so far?
                match most_constrained {
                    (_, Some(n)) if count >= n => {}
                    _ => {
                        most_constrained = (Some(section), Some(count));
                    }
                }
            }

            // did we find any sections that can be placed?
            let (Some(section), Some(options)) = most_constrained else {
                break;
            };

            // randomly choose one of the available placements
            let winner = fastrand::usize(1..=options);

            // find that placement
            let mut count = 0;
            'time_loop: for &TimeSlotWithOptionalPriority { time_slot, .. } in &input.sections[section].time_slots {
                for maybe_room in &rooms_adapter(&input.sections[section].rooms) {
                    if !input.allows_destination(section, time_slot, *maybe_room) {
                        continue;
                    }
                    match schedule.has_hard_conflict(input, section, time_slot, maybe_room, pins) {
                        Some((true, _)) => continue 'time_loop,
                        Some(_) => continue,
                        None => {
                            count += 1;
                            if count == winner {
                                let _undo = move_section(input, &mut schedule, section, time_slot, maybe_room);
                                break 'time_loop;
                            }
                        }
                    }
                }
            }
        }

        // best pre-climb score we've seen?
        match best_pre_climb_score {
            Some(best_pre_climb_score) if best_pre_climb_score < schedule.score => {}

            _ => {
                best_pre_climb_score = Some(schedule.score);

                // do a climb
                let mut log = Vec::new();
                if !stopped() {
                    climb(input, &mut schedule, &mut log, pins);
                }

                // is this a new best?
                match best {
                    Some(Schedule { score, .. }) if score <= schedule.score => {}

                    _ => {
                        let score = schedule.score;
                        best = Some(schedule);
                        if score.is_zero() {
                            println!("perfect score found, quitting warmup");
                            break;
                        }
                    }
                }
            }
        }
    }

    println!("warmup tried {} schedules", count);
    best
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Move {
    pub section: usize,
    pub time_slot: Option<usize>,
    pub room: Option<usize>,
}

pub fn climb(input: &Input, schedule: &mut Schedule, log: &mut Vec<PlacementLog>, taboo: &[usize]) {
    let zero = Score::new();
    let mut by_score = Vec::new();
    for i in 0..input.sections.len() {
        by_score.push(i);
    }

    // keep making greedy, single-step changes until no single-step improvements are possible
    loop {
        let mut best_delta = None;
        let mut best_move = None;

        // examine sections from highest current score to lowest
        by_score.sort_unstable_by_key(|section| zero - schedule.placements[*section].score);
        for &section in &by_score {
            // moving a section with zero score can only make things worse
            if schedule.placements[section].score.is_zero() {
                break;
            }

            // the best we can hope for is dropping this section's score to zero,
            // so if we already have a move better than that then stop searching
            if let Some(best) = best_delta {
                if zero - best > schedule.placements[section].score {
                    break;
                }
            }

            // skip taboo moves
            if taboo.contains(&section) {
                continue;
            }

            // try each time slot/room combination
            'time_loop: for &TimeSlotWithOptionalPriority { time_slot, .. } in &input.sections[section].time_slots {
                for room in rooms_adapter(&input.sections[section].rooms) {
                    if !input.allows_destination(section, time_slot, room) {
                        continue;
                    }
                    // the current location is off limits, i.e., no moves that do not move anything
                    if schedule.placements[section].time_slot == Some(time_slot)
                        && schedule.placements[section].room == room
                    {
                        continue;
                    }

                    // not allowed to displace anything from the taboo list
                    if let Some((time_based, taboo)) =
                        schedule.has_hard_conflict(input, section, time_slot, &room, taboo)
                    {
                        if taboo {
                            if time_based {
                                continue 'time_loop;
                            }
                            continue;
                        }
                    };

                    let candidate = Move { section, time_slot: Some(time_slot), room };
                    let delta = try_one_move(input, schedule, &candidate);

                    // only consider moves that were improvements
                    if delta < zero && best_delta.is_none_or(|best| delta < best) {
                        best_delta = Some(delta);
                        best_move = Some(candidate);
                    }
                }
            }
        }

        // did we find an improving move?
        let Some(Move { section, time_slot: Some(ts), room }) = best_move else {
            // no viable moves found
            break;
        };

        // apply the move, but do not add it to the taboo list
        let log_entry = move_section(input, schedule, section, ts, &room);
        log.push(log_entry);
    }
}

// try a single section move then undo it, and return the score delta it created
pub fn try_one_move(input: &Input, schedule: &mut Schedule, candidate_move: &Move) -> Score {
    let &Move { section, time_slot: Some(ts), room } = candidate_move else {
        panic!("try_one_move called with no time slot");
    };
    speculative_move_section(input, schedule, section, ts, &room)
}

pub fn step_down(input: &Input, schedule: &mut Schedule, walk: &mut Walk) -> bool {
    // do not prioritize scores that we know we cannot improve
    let first_non_optimum_priority = schedule.first_non_optimum_priority();

    // gather a list of potential moves with their local scores

    // for each section
    let mut candidates = Vec::new();
    for section in 0..input.sections.len() {
        // skip taboo moves
        if walk.taboo.contains(&section) {
            continue;
        }

        // try each time slot
        'time_loop: for &TimeSlotWithOptionalPriority { time_slot, .. } in &input.sections[section].time_slots {
            for room in rooms_adapter(&input.sections[section].rooms) {
                if !input.allows_destination(section, time_slot, room) {
                    continue;
                }
                let candidate = Move { section, time_slot: Some(time_slot), room };

                // the current location is off limits, i.e., no moves that do not move anything
                if schedule.placements[section].time_slot == candidate.time_slot
                    && schedule.placements[section].room == candidate.room
                {
                    continue;
                }

                // not allowed to displace anything from the taboo list
                if let Some((time_based, taboo)) =
                    schedule.has_hard_conflict(input, section, time_slot, &room, &walk.taboo)
                {
                    if taboo {
                        if time_based {
                            continue 'time_loop;
                        }
                        continue;
                    }
                };

                candidates.push((
                    schedule.placements[section].score.first_non_optimum(first_non_optimum_priority),
                    candidate,
                ));
            }
        }
    }

    // no moves possible?
    if candidates.is_empty() {
        return false;
    }

    // sort by highest priority first
    candidates.sort_unstable();

    // group by priority levels
    let mut candidate = None;
    for chunk in candidates.chunk_by(|(a, _), (b, _)| a == b) {
        // toss a coin at each priority level to use it or move on
        if fastrand::bool() {
            // group this priority level by section
            let by_section: Vec<&[(u8, Move)]> =
                chunk.chunk_by(|(_, Move { section: a, .. }), (_, Move { section: b, .. })| a == b).collect();

            // pick a section
            let by_section_index = fastrand::usize(0..by_section.len());
            let one_section = &by_section[by_section_index];

            // pick a placement for that section
            let index = fastrand::usize(0..one_section.len());
            candidate = Some(one_section[index].1.clone());
            break;
        }
    }
    if candidate.is_none() {
        let index = fastrand::usize(0..candidates.len());
        candidate = Some(candidates[index].1.clone());
    }
    let Some(Move { section, time_slot: Some(ts), room }) = candidate else {
        return false;
    };

    // apply the move and add the section that was moved to the taboo list
    walk.taboo.push(section);
    let log_entry = move_section(input, schedule, section, ts, &room);
    walk.step_log.push(log_entry);

    true
}

pub fn depth_first_search(input: &Input, schedule: &mut Schedule, walk: &mut Walk, depth: usize) {
    // the best sequence of steps we have found so far and its score
    let mut best_moves = Vec::new();
    let mut best_score = schedule.score;

    // the current sequence
    let mut current = Vec::new();

    // kick off the search
    dfs_helper(input, schedule, walk, depth - 1, &mut best_moves, &mut best_score, &mut current);

    // apply the moves if any
    for elt in best_moves {
        let Move { section, time_slot, room } = elt;
        walk.step_log.push(move_section(input, schedule, section, time_slot.unwrap(), &room));
    }
}

fn dfs_helper(
    input: &Input,
    schedule: &mut Schedule,
    walk: &mut Walk,
    depth: usize,
    best_moves: &mut Vec<Move>,
    best_score: &mut Score,
    current: &mut Vec<Move>,
) {
    // for each section
    for section in 0..input.sections.len() {
        if walk.stopped() {
            return;
        }
        // ignore taboo sections and sections with zero scores
        if walk.taboo.contains(&section) || schedule.placements[section].score.is_zero() {
            continue;
        }

        // at a leaf in the search? see if moving this section even has a possiblity
        // of improving on the best score so far
        if depth == 0 && schedule.score - schedule.placements[section].score >= *best_score {
            continue;
        }

        // try each time slot/room combination
        'time_loop: for &TimeSlotWithOptionalPriority { time_slot, .. } in &input.sections[section].time_slots {
            for room in rooms_adapter(&input.sections[section].rooms) {
                if !input.allows_destination(section, time_slot, room) {
                    continue;
                }
                // the current location is off limits, i.e., no moves that do not move anything
                if schedule.placements[section].time_slot == Some(time_slot)
                    && schedule.placements[section].room == room
                {
                    continue;
                }

                if let Some((time_based, taboo)) =
                    schedule.has_hard_conflict(input, section, time_slot, &room, &walk.taboo)
                {
                    // not allowed to displace anything from the taboo list
                    // and if we are at a leaf in the search, displacing anything
                    // is unlikely to help matters
                    if taboo || depth == 0 {
                        if time_based {
                            continue 'time_loop;
                        }
                        continue;
                    }
                };

                // make the move
                let candidate = Move { section, time_slot: Some(time_slot), room };
                if depth == 0 {
                    // special case for leaf of search
                    let delta = try_one_move(input, schedule, &candidate);
                    if schedule.score + delta < *best_score {
                        current.push(candidate);
                        *best_moves = current.clone();
                        *best_score = schedule.score + delta;
                        current.pop();
                    }
                } else {
                    walk.taboo.push(section);
                    walk.step_log.push(move_section(input, schedule, section, time_slot, &room));
                    current.push(candidate);

                    // improvement?
                    if schedule.score < *best_score {
                        *best_moves = current.clone();
                        *best_score = schedule.score;
                    }

                    // recursive call
                    dfs_helper(input, schedule, walk, depth - 1, best_moves, best_score, current);

                    // undo the move
                    walk.taboo.pop();
                    revert_move(input, schedule, &walk.step_log.pop().unwrap());
                    current.pop();
                }
            }
        }
    }
}

#[cfg(test)]
mod scoped_tests {
    use super::*;

    use crate::shared_day_off_tests::owned_input;

    fn independent_sections() -> Input {
        let mut input = owned_input();
        input.sections.truncate(3);
        input.faculty.clear();
        input.criteria.clear();
        for section in &mut input.sections {
            section.criteria.clear();
            section.faculty.clear();
            section.neighbors.clear();
        }
        input
    }

    #[test]
    fn warmup_reserves_the_only_slot_for_the_most_constrained_activity() {
        let mut input = independent_sections();
        for section in &mut input.sections {
            section.rooms.truncate(1);
        }
        input.sections[0].time_slots.truncate(2);
        input.sections[1].time_slots.truncate(1);
        let mut baseline = Schedule::new(&input);
        move_section(&input, &mut baseline, 0, 0, &Some(0));
        move_section(&input, &mut baseline, 2, 2, &Some(0));

        let result = warmup_scoped(&input, 1, None, &[2], Some(&baseline)).unwrap();
        assert!(result.score.is_zero());
        assert_eq!(result.placements[0].time_slot, Some(1));
        assert_eq!(result.placements[1].time_slot, Some(0));
        assert_eq!(result.placements[2].time_slot, Some(2));
    }

    #[test]
    fn fallback_keeps_a_quarter_of_forward_steps_and_undo_reverses_the_climb() {
        let mut input = independent_sections();
        input.sections.resize(6, input.sections[0].clone());
        for (index, section) in input.sections.iter_mut().enumerate() {
            section.name = format!("S{index}");
            section.rooms.clear();
            section.time_slots.truncate(2);
        }
        let mut schedule = Schedule::new(&input);
        let original = schedule.score;
        let mut walk = Walk::with_pins(original, None, &[5]);
        for _ in 0..5 {
            assert!(walk.step_forward(&input, &mut schedule));
        }
        assert!(!walk.step_forward(&input, &mut schedule));
        walk.fall_back(&input, &mut schedule);
        assert_eq!(walk.distance(), 1);
        assert_eq!(walk.taboo.len(), 2);
        assert_eq!(schedule.score.unplaced(), 1);
        assert_eq!(schedule.placements[5].time_slot, None);
        walk.step_back(&input, &mut schedule);
        assert_eq!(walk.taboo, [5]);
        assert!(walk.step_log.is_empty());
        assert!(schedule.score == original);
        assert!(schedule.placements.iter().all(|p| p.time_slot.is_none()));
    }

    #[test]
    fn dfs_can_displace_a_time_conflict_even_when_the_first_room_is_pinned() {
        let mut input = independent_sections();
        input.sections[0].time_slots.truncate(1);
        input.sections[0].hard_conflicts.push(1);
        input.sections[1].hard_conflicts.push(0);
        input.sections[1].rooms.clear();
        input.sections[1].time_slots.truncate(2);
        let mut schedule = Schedule::new(&input);
        move_section(&input, &mut schedule, 1, 0, &None);
        move_section(&input, &mut schedule, 2, 0, &Some(0));
        let mut walk = Walk::with_pins(schedule.score, None, &[2]);
        let original = schedule.score;

        depth_first_search(&input, &mut schedule, &mut walk, 1);
        assert!(walk.step_log.is_empty());
        assert!(schedule.score == original);

        depth_first_search(&input, &mut schedule, &mut walk, 2);
        assert_eq!(walk.step_log.len(), 2);
        assert_eq!(walk.taboo, [2]);
        assert!(schedule.score.is_zero());
        assert_eq!(schedule.placements[0].room, Some(1));
        assert_eq!(schedule.placements[1].time_slot, Some(1));
        assert_eq!(schedule.placements[2].room, Some(0));

        while let Some(log) = walk.step_log.pop() {
            revert_move(&input, &mut schedule, &log);
        }
        assert!(schedule.score == original);
        assert_eq!(schedule.placements[0].time_slot, None);
        assert_eq!(schedule.placements[1].time_slot, Some(0));
        assert!(schedule.room_placements[1].used_time_slots.is_empty());
    }

    #[test]
    fn rehoming_preserves_pinned_unplaced_sections_and_occupants() {
        let mut input = independent_sections();
        for section in &mut input.sections {
            section.rooms.clear();
            section.time_slots.truncate(1);
            section.hard_conflicts.clear();
        }
        input.sections[1].time_slots = input.sections[0].time_slots.clone();
        input.sections[0].hard_conflicts.push(1);
        input.sections[1].hard_conflicts.push(0);
        let slot = input.sections[0].time_slots[0].time_slot;
        let mut schedule = Schedule::new(&input);
        move_section(&input, &mut schedule, 0, slot, &None);
        let mut walk = Walk::with_pins(schedule.score, None, &[0, 2]);
        walk.rehome(schedule.score);
        assert!(!walk.step_forward(&input, &mut schedule));
        assert_eq!(schedule.placements[0].time_slot, Some(slot));
        assert_eq!(schedule.placements[1].time_slot, None);
        assert_eq!(schedule.placements[2].time_slot, None);
    }
}
