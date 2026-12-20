use super::cnf::Encoding;
use super::error::{Result, err};
use super::input::*;
use super::sat_criteria::*;
use super::sat_prep::{PreparedCnf, TotalizerOrder};
use super::score::*;
use super::solver::*;
use crate::options::{SatOpts, Search};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::error::Error;
use std::fmt;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

// Probe measurements cover only Kissat setup and solving, excluding CNF preparation.
struct ProbeTiming {
    priority: u8,
    constraints: usize,
    allowed: ScoreLevel,
    variables: i32,
    clauses: usize,
    order: TotalizerOrder,
    seconds: f64,
    result: &'static str,
}

pub(crate) type PlacementPins = BTreeMap<usize, (Option<usize>, Option<usize>)>;
/// A restricted room may be retained only at the incumbent slot.
pub(crate) type RestrictedRooms = BTreeMap<(usize, usize), Option<usize>>;
pub(crate) type CandidateFilter<'a> = dyn FnMut(&Schedule) -> Result<bool> + 'a;

pub(crate) struct SatProbe {
    pub priority: u8,
    pub hallpasses: ScoreLevel,
    pub variables: i32,
    pub clauses: usize,
}

pub(crate) struct SatControl<'a, 'filter> {
    pub stop: Option<&'a AtomicBool>,
    pub filter: Option<&'filter mut CandidateFilter<'filter>>,
    pub probe: Option<&'a dyn Fn(SatProbe)>,
}

#[derive(Debug)]
pub(crate) struct HardInfeasible;

impl fmt::Display for HardInfeasible {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("No solution using only hard constraints")
    }
}
impl Error for HardInfeasible {}

struct SatRun<'a, 'filter> {
    config: &'a SatOpts,
    criteria: &'a SatCriteria,
    prepared: PreparedCnf,
    timings: Vec<ProbeTiming>,
    stop: Option<&'a AtomicBool>,
    filter: Option<&'filter mut CandidateFilter<'filter>>,
    probe: Option<&'a dyn Fn(SatProbe)>,
    excluded: Vec<Vec<i32>>,
    fixed_unplaced: ScoreLevel,
}

impl<'a> SatRun<'a, '_> {
    fn new(
        config: &'a SatOpts,
        input: &Input,
        criteria: &'a SatCriteria,
        pins: &PlacementPins,
        rooms: &RestrictedRooms,
    ) -> Result<Self> {
        let fixed_unplaced = input
            .sections
            .iter()
            .enumerate()
            .filter(|(index, section)| {
                !input.is_contained(*index)
                    && (section.time_slots.is_empty() || pins.get(index).is_some_and(|(time, _)| time.is_none()))
            })
            .count();
        let fixed_unplaced =
            ScoreLevel::try_from(fixed_unplaced).map_err(|_| "too many unplaced activities to score")?;
        Ok(Self {
            config,
            criteria,
            prepared: PreparedCnf::new(input, criteria, config, pins, rooms)?,
            timings: Vec::new(),
            stop: None,
            filter: None,
            probe: None,
            excluded: Vec::new(),
            fixed_unplaced,
        })
    }

    fn absolute_score(&self, mut counts: Score) -> Score {
        counts.levels[LEVEL_FOR_UNPLACED_SECTION as usize] += self.fixed_unplaced;
        counts
    }

    // Record successful, infeasible, and failed calls even when reporting is disabled.
    fn solve(
        &mut self,
        input: &Input,
        encoding: &mut Encoding,
        priority: u8,
        limits: &Score,
    ) -> Result<Option<HashSet<i32>>> {
        let start = Instant::now();
        for clause in &self.excluded {
            encoding.add_clause(clause.clone());
        }
        if let Some(probe) = self.probe {
            probe(SatProbe {
                priority,
                hallpasses: limits.levels[priority as usize],
                variables: encoding.last_var,
                clauses: encoding.clauses.len(),
            });
        }
        let result = loop {
            if self.stop.is_some_and(|stop| stop.load(Ordering::Relaxed)) {
                return err("SAT solve interrupted");
            }
            match encoding.solve_interruptible(self.config.kissat, self.stop) {
                Ok(Some(model)) if self.filter.is_some() => {
                    let schedule = decode_solution(input, encoding, &model)?;
                    if self.filter.as_mut().expect("candidate filter")(&schedule)? {
                        break Ok(Some(model));
                    }

                    // Auxiliary SAT variables can differ for the same timetable.
                    // Exclude the room/time vector across this and later probes.
                    let mut clause: Vec<_> = encoding
                        .section_time_vars
                        .values()
                        .chain(encoding.section_room_vars.values())
                        .map(|&var| if model.contains(&var) { -var } else { var })
                        .collect();
                    clause.sort_unstable();
                    encoding.add_clause(clause.clone());
                    self.excluded.push(clause);
                }
                result => break result,
            }
        };
        self.timings.push(ProbeTiming {
            priority,
            constraints: self.criteria.criteria_at_priority(priority).len(),
            allowed: limits.levels[priority as usize],
            variables: encoding.last_var,
            clauses: encoding.clauses.len(),
            order: self.config.totalizer_order,
            seconds: start.elapsed().as_secs_f64(),
            result: match &result {
                Ok(Some(_)) => "SAT",
                Ok(None) => "UNSAT",
                Err(_) => "ERROR",
            },
        });
        result.map_err(|e| format!("Error solving SAT instance: {e}").into())
    }
}

impl Drop for SatRun<'_, '_> {
    fn drop(&mut self) {
        if self.config.sat_timings {
            println!("\nKissat timings (constraints at probed priority; variables/clauses for complete probe):");
            for t in &self.timings {
                println!(
                    "priority={} constraints={} allowed={} variables={} clauses={} order={} seconds={:.2} result={}",
                    t.priority, t.constraints, t.allowed, t.variables, t.clauses, t.order, t.seconds, t.result
                );
            }
        }
    }
}

// Generate a schedule using the SAT-based approach.
//
// This function encodes the scheduling problem as a SAT instance, solves it using an
// incremental approach to minimize violations at each priority level, and then constructs
// a schedule from the solution.
pub fn generate_schedule(
    config: &SatOpts,
    input: &Input,
    save: impl FnMut(&Schedule, &str) -> Result<()>,
) -> Result<Schedule> {
    generate_schedule_interruptible(config, input, None, save)
}

pub fn generate_schedule_interruptible(
    config: &SatOpts,
    input: &Input,
    stop: Option<&AtomicBool>,
    save: impl FnMut(&Schedule, &str) -> Result<()>,
) -> Result<Schedule> {
    generate_scoped_schedule(config, input, &PlacementPins::new(), &RestrictedRooms::new(), stop, None, save)
}

fn generate_scoped_schedule<'filter>(
    config: &SatOpts,
    input: &Input,
    pins: &PlacementPins,
    rooms: &RestrictedRooms,
    stop: Option<&AtomicBool>,
    filter: Option<&'filter mut CandidateFilter<'filter>>,
    save: impl FnMut(&Schedule, &str) -> Result<()>,
) -> Result<Schedule> {
    generate_observed_schedule(config, input, pins, rooms, SatControl { stop, filter, probe: None }, save)
}

pub(crate) fn generate_observed_schedule<'filter>(
    config: &SatOpts,
    input: &Input,
    pins: &PlacementPins,
    rooms: &RestrictedRooms,
    control: SatControl<'_, 'filter>,
    mut save: impl FnMut(&Schedule, &str) -> Result<()>,
) -> Result<Schedule> {
    let start_time = Instant::now();

    // Convert the input to a SAT criteria structure
    let sat_criteria = SatCriteria::from_input(input)?;
    let mut run = SatRun::new(config, input, &sat_criteria, pins, rooms)?;
    validate_minimum_hallpasses(config, &run.prepared)?;
    run.stop = control.stop;
    run.filter = control.filter;
    run.probe = control.probe;
    println!(
        "Loaded {} constraints across {} priority levels",
        sat_criteria.total_criteria_count(),
        sat_criteria.max_priority() + 1
    );

    // Track maximum violations allowed using a score vector
    let mut max_violations = Score::new();

    // the best schedule so far
    let mut best: Option<Schedule> = None;

    // Process each priority level in order
    let max_priority = sat_criteria.max_priority().min(config.stop_after_priority.unwrap_or(MAX_PRIORITY));
    let mut certified = 0;
    let mut certification_open = true;
    for priority in 0..=max_priority {
        if priority > 0 && run.prepared.hallpass_count(priority) == 0 {
            // A vacuous level cannot improve on the last model.
            if certification_open && let Some(schedule) = &mut best {
                certified = priority as usize + 1;
                schedule.optimum_score_prefix = schedule.score.levels[..certified].to_vec();
                if priority == max_priority {
                    save(schedule, &format!("SAT generated: up to priority level {priority}"))?;
                }
            }
            continue;
        }

        // Only resolved probes can extend a certified prefix.
        let first_probe = run.timings.len();
        best = if config.search != Search::Linear {
            solve_binary(input, &mut run, priority, &mut max_violations, |schedule| {
                let mut candidate = schedule.clone();
                candidate.optimum_score_prefix.truncate(certified);
                save(&candidate, &format!("SAT generated: probing priority level {priority}"))?;
                Ok(())
            })?
        } else {
            solve_at_priority_level(input, &mut run, priority, &mut max_violations)?
        };
        if best.is_none() {
            if priority == 0 {
                return err("Failed to find a solution that satisfies hard constraints");
            }
            println!("  Failed to find solution at priority level {}, keeping best schedule so far", priority);
            break;
        }

        // save after each priority level
        let msg = format!("SAT generated: up to priority level {priority}");
        let Some(schedule) = &mut best else {
            unreachable!("best schedule cannot be none");
        };
        let index = priority as usize;
        let starting_bound_proven = config.minimum_hallpasses.at_priority(priority) == 0
            || run.timings.get(first_probe).is_some_and(|probe| probe.result == "UNSAT");
        certification_open &=
            starting_bound_proven && schedule.score.levels[index] == run.absolute_score(max_violations).levels[index];
        if certification_open {
            certified = index + 1;
        }
        schedule.optimum_score_prefix = schedule.score.levels[..certified].to_vec();
        save(schedule, msg.as_str())?;
    }
    let absolute_score = run.absolute_score(max_violations);
    println!("\r{}\x1b[K", absolute_score);

    if let Some(schedule) = best {
        // Sanity check: compare max_violations with schedule score
        if absolute_score.levels[..=max_priority as usize] != schedule.score.levels[..=max_priority as usize] {
            println!("\nWARNING: Inconsistency detected in violation counts:");
            println!("  Search algorithm found: {}", absolute_score);
            println!("  Solution reports:       {}", schedule.score);
        }

        println!("Total solving time: {:?}\n", start_time.elapsed());

        Ok(schedule)
    } else {
        err("finished search without finding a viable schedule")
    }
}

fn validate_minimum_hallpasses(config: &SatOpts, prepared: &PreparedCnf) -> Result<()> {
    if config.search != Search::Linear {
        return Ok(());
    }
    for priority in 1..=MAX_PRIORITY {
        let minimum = config.minimum_hallpasses.at_priority(priority);
        let count = prepared.hallpass_count(priority);
        if minimum as usize > count {
            let suffix = if count == 1 { "" } else { "es" };
            return err(format!(
                "Minimum hallpass count {minimum} exceeds the {count} hallpass{suffix} at priority level {priority}"
            ));
        }
    }

    Ok(())
}

// Erase the remainder of the line because speculative counts can shrink between probes.
fn print_progress(limits: &Score, priority: u8, range: Option<(ScoreLevel, ScoreLevel)>) {
    print!("\r<");
    let mut sep = "";
    for p in 0..=priority {
        if limits.levels[p as usize] > 0 || p == priority {
            print!("{}{}×{}", sep, p, limits.levels[p as usize]);
            sep = ",";
        }
    }
    if let Some((lower, upper)) = range {
        print!("∈[{lower},{upper}]");
    }
    print!("\x1b[K");
    let _ = std::io::stdout().flush();
}

// Solve for a specific priority level, finding minimum violations.
fn solve_at_priority_level(
    input: &Input,
    run: &mut SatRun<'_, '_>,
    priority: u8,
    max_violations: &mut Score,
) -> Result<Option<Schedule>> {
    // Reset violations at this priority level to the configured starting point.
    max_violations.levels[priority as usize] = run.config.minimum_hallpasses.at_priority(priority);

    // Try to solve with increasing number of violations until we find a solution
    loop {
        // Create the SAT instance using current violations from max_violations
        let mut encoding = run.prepared.instance(max_violations, priority);
        let hallpass_count = encoding.hallpasses.get(&priority).map_or(0, HashSet::len);
        let hallpass_count = ScoreLevel::try_from(hallpass_count)
            .map_err(|_| format!("Priority level {priority} has too many hallpasses to score"))?;

        print_progress(max_violations, priority, None);

        // Solve the SAT instance
        match run.solve(input, &mut encoding, priority, max_violations) {
            Ok(Some(model)) => {
                // Convert the SAT solution into a schedule
                let schedule = decode_solution(input, &encoding, &model)?;
                verify_solution_score(
                    input,
                    &schedule,
                    model_problems(&encoding, &model),
                    priority,
                    run.fixed_unplaced,
                );
                return Ok(Some(schedule));
            }
            Ok(None) => {
                // quit early if we fail to handle hard constraints
                if priority == 0 {
                    if run.excluded.is_empty() {
                        return Err(Box::new(HardInfeasible));
                    }
                    return err("No complete timetable passed the candidate acceptance checks");
                }

                // Once all hallpasses are allowed, a larger limit cannot change the result.
                if max_violations.levels[priority as usize] >= hallpass_count {
                    return Ok(None);
                }

                // Increment violations at this priority level and try again
                max_violations.levels[priority as usize] += 1;
            }
            Err(e) => {
                return Err(e);
            }
        }
    }
}

// Binary probes retain feasible refinements while only certifying completed priorities.
fn solve_binary(
    input: &Input,
    run: &mut SatRun<'_, '_>,
    priority: u8,
    limits: &mut Score,
    mut save: impl FnMut(&Schedule) -> Result<()>,
) -> Result<Option<Schedule>> {
    let index = priority as usize;
    let count = run.prepared.hallpass_count(priority);
    let mut upper = ScoreLevel::try_from(count)
        .map_err(|_| format!("Priority level {priority} has too many hallpasses to score"))?;
    let mut lower = run.config.minimum_hallpasses.at_priority(priority);
    if lower > upper {
        return err(format!(
            "Minimum hallpass count {lower} exceeds the {upper} hallpasses at priority level {priority}"
        ));
    }
    if priority == 0 {
        upper = 0;
    }
    let mut probe = lower;
    let mut best = None;
    // Feasible probes lower the ceiling; infeasible probes exclude their entire prefix.
    loop {
        limits.levels[index] = probe;
        print_progress(limits, priority, Some((lower, upper)));
        let mut encoding = run.prepared.instance(limits, priority);
        match run.solve(input, &mut encoding, priority, limits)? {
            Some(model) => {
                let mut schedule = decode_solution(input, &encoding, &model)?;
                schedule.optimum_score_prefix = run.absolute_score(*limits).levels[..index].to_vec();
                save(&schedule)?;
                upper = probe;
                best = Some((schedule, model_problems(&encoding, &model)));
            }
            None => {
                if priority == 0 {
                    if run.excluded.is_empty() {
                        return Err(Box::new(HardInfeasible));
                    }
                    return err("No complete timetable passed the candidate acceptance checks");
                }
                if probe == upper {
                    return Ok(None);
                }
                lower = probe + 1;
            }
        }

        // A retained model certifies the ceiling once every smaller bound is ruled out.
        if lower == upper
            && let Some((schedule, problems)) = best
        {
            limits.levels[index] = upper;
            verify_solution_score(input, &schedule, problems, priority, run.fixed_unplaced);
            return Ok(Some(schedule));
        }
        probe = lower + (upper - lower) / 2;
    }
}

// Create the basic variables for sections, time slots, and rooms.
pub(super) fn create_basic_variables(input: &Input, encoding: &mut Encoding) -> Result<()> {
    // Create section-room variables
    for (section_i, section) in input.sections.iter().enumerate() {
        for room_i in section.rooms.iter().map(|r| r.room) {
            let var = encoding.new_var();
            encoding.section_room_vars.insert((section_i, room_i), var);
        }
    }

    // Create section-time variables
    for (section_i, section) in input.sections.iter().enumerate() {
        for time_slot_i in section.time_slots.iter().map(|t| t.time_slot) {
            let var = encoding.new_var();
            encoding.section_time_vars.insert((section_i, time_slot_i), var);
        }
    }

    Ok(())
}

// A single absence literal disables both requirements and prevents
// an omitted meeting from occupying a time or a room.
fn require_choice(encoding: &mut Encoding, choices: &[i32], absent: Option<&i32>) {
    let mut clause = choices.to_vec();
    if let Some(&absent) = absent {
        clause.push(absent);
        for &choice in choices {
            encoding.add_clause(vec![-absent, -choice]);
        }
    }
    encoding.add_clause(clause);
}

// Encode the basic constraints of the timetabling problem:
// 1. Each section must be assigned exactly one time slot
// 2. Each section must be assigned exactly one room (if it has available rooms)
pub(super) fn encode_basic_constraints(
    input: &Input,
    encoding: &mut Encoding,
    pins: &PlacementPins,
    absences: &BTreeMap<usize, i32>,
) -> Result<()> {
    // Group variables by section for easier processing
    let mut section_to_rooms: HashMap<usize, Vec<i32>> = HashMap::new();
    let mut section_to_times: HashMap<usize, Vec<i32>> = HashMap::new();

    // Organize variables by section
    for (&(section, _room), &var) in &encoding.section_room_vars {
        section_to_rooms.entry(section).or_default().push(var);
    }

    for (&(section, _time_slot), &var) in &encoding.section_time_vars {
        section_to_times.entry(section).or_default().push(var);
    }

    // Constraint 1: Each section must be assigned exactly one room (if it has available rooms)
    // Scoped solves preserve both placed and unplaced activities. Keep the
    // original variables and scoring domains available to all encoders.
    for (&section, &(time, room)) in pins {
        if section >= input.sections.len()
            || time.is_some_and(|time| !encoding.section_time_vars.contains_key(&(section, time)))
            || room.is_some_and(|room| !encoding.section_room_vars.contains_key(&(section, room)))
            || (time.is_none() && room.is_some())
            || (time.is_some() && room.is_none() && !input.sections[section].rooms.is_empty())
        {
            return err("invalid pinned placement");
        }
    }
    let literals: Vec<_> = encoding
        .section_time_vars
        .iter()
        .filter_map(|(&(section, option), &var)| {
            pins.get(&section).map(|&(time, _)| if Some(option) == time { var } else { -var })
        })
        .chain(encoding.section_room_vars.iter().filter_map(|(&(section, option), &var)| {
            pins.get(&section).map(|&(_, room)| if Some(option) == room { var } else { -var })
        }))
        .collect();
    for literal in literals {
        encoding.add_clause(vec![literal]);
    }
    for (section, room_vars) in section_to_rooms {
        if pins.contains_key(&section) {
            continue;
        }
        if input.sections[section].time_slots.is_empty() {
            for var in room_vars {
                encoding.add_clause(vec![-var]);
            }
            continue;
        }

        // At least one room must be assigned
        require_choice(encoding, &room_vars, absences.get(&section));

        // At most one room must be assigned
        encoding.pairwise_at_most_one(&room_vars);
    }

    // Constraint 2: Each section must be assigned exactly one time slot
    for (section, time_vars) in section_to_times {
        if pins.contains_key(&section) {
            continue;
        }
        if time_vars.is_empty() {
            return err(format!("Section {} has no available time slots", input.sections[section].name));
        }

        // At least one time slot must be assigned
        require_choice(encoding, &time_vars, absences.get(&section));

        // At most one time slot must be assigned
        encoding.pairwise_at_most_one(&time_vars);
    }

    // Both components keep their individual time variables. A selected
    // member implies a compatible partner and the identical room.
    for (i, partner) in input.partners.iter().enumerate() {
        let Some(p) = partner else { continue };
        let other = &input.sections[p.other];
        for slot in &input.sections[i].time_slots {
            let mut clause = vec![-encoding.section_time_vars[&(i, slot.time_slot)]];
            for mate in &other.time_slots {
                let (short, long) = if p.short { (slot, mate) } else { (mate, slot) };
                if input.compatible(short.time_slot, long.time_slot) {
                    clause.push(encoding.section_time_vars[&(p.other, mate.time_slot)]);
                }
            }
            encoding.add_clause(clause);
        }
        for room in &input.sections[i].rooms {
            let var = encoding.section_room_vars[&(i, room.room)];
            let mate = encoding.section_room_vars[&(p.other, room.room)];
            encoding.add_clause(vec![-var, mate]);
        }
    }
    Ok(())
}

// Encode the constraint that two sections cannot be in the same room
// at overlapping time slots.
pub(super) fn encode_room_conflicts(input: &Input, encoding: &mut Encoding) -> Result<()> {
    // Group sections by room
    let mut room_to_sections: HashMap<usize, Vec<usize>> = HashMap::new();

    for &(section, room) in encoding.section_room_vars.keys() {
        room_to_sections.entry(room).or_default().push(section);
    }

    // For each room, prevent overlapping section assignments
    for (room, sections) in room_to_sections {
        encode_room_pairs(input, encoding, room, &sections)?;
    }
    Ok(())
}

fn encode_room_pairs(input: &Input, encoding: &mut Encoding, room: usize, sections: &[usize]) -> Result<()> {
    // For each pair of sections that could use this room
    for i in 0..sections.len() {
        for j in (i + 1)..sections.len() {
            // skip if these two sections are in hard conflict with each other
            if !input.room_exclusive(room, sections[i], sections[j])
                || input.sections[sections[i]].hard_conflicts.contains(&sections[j])
            {
                continue;
            }
            encode_room_conflict(input, encoding, sections[i], sections[j], room)?;
        }
    }
    Ok(())
}

// Encode the constraint that two sections cannot be in the same room
// at overlapping time slots.
fn encode_room_conflict(
    input: &Input,
    encoding: &mut Encoding,
    section_a: usize,
    section_b: usize,
    room: usize,
) -> Result<()> {
    // Get room variables for both sections - must exist if we've initialized correctly
    if !encoding.section_room_vars.contains_key(&(section_a, room)) {
        return err(format!("Missing variable for section {}, room {}", section_a, room));
    }
    if !encoding.section_room_vars.contains_key(&(section_b, room)) {
        return err(format!("Missing variable for section {}, room {}", section_b, room));
    }

    let room_var_a = encoding.section_room_vars[&(section_a, room)];
    let room_var_b = encoding.section_room_vars[&(section_b, room)];

    // Get time slots for both sections
    let section_a_time_slots: Vec<usize> = input.sections[section_a].time_slots.iter().map(|ts| ts.time_slot).collect();
    let section_b_time_slots: Vec<usize> = input.sections[section_b].time_slots.iter().map(|ts| ts.time_slot).collect();

    // Check each pair of potentially conflicting time slots
    for &time_a in &section_a_time_slots {
        for &time_b in &section_b_time_slots {
            // Skip if the time slots don't conflict
            if !input.meetings_overlap(section_a, time_a, section_b, time_b) {
                continue;
            }

            // Get time slot variables - must exist if we've initialized correctly
            if !encoding.section_time_vars.contains_key(&(section_a, time_a)) {
                return err(format!("Missing variable for section {}, time slot {}", section_a, time_a));
            }
            if !encoding.section_time_vars.contains_key(&(section_b, time_b)) {
                return err(format!("Missing variable for section {}, time slot {}", section_b, time_b));
            }

            let time_var_a = encoding.section_time_vars[&(section_a, time_a)];
            let time_var_b = encoding.section_time_vars[&(section_b, time_b)];

            // Add clause: ~(A_time & A_room & B_time & B_room)
            // Which is equivalent to: (!A_time | !A_room | !B_time | !B_room)
            encoding.add_clause(vec![-time_var_a, -room_var_a, -time_var_b, -room_var_b]);
        }
    }

    Ok(())
}

// Link section placements to room occupancy and exclude overlapping occupancy.
pub(super) fn encode_room_occupancy(input: &Input, encoding: &mut Encoding) -> Result<()> {
    let mut rooms = BTreeMap::<usize, BTreeMap<(usize, SectionBlock), Vec<usize>>>::new();
    for &(section, room) in encoding.section_room_vars.keys() {
        if !input.sections[section].reserves_room {
            continue;
        }
        for slot in &input.sections[section].time_slots {
            rooms.entry(room).or_default().entry((slot.time_slot, input.block(section))).or_default().push(section);
        }
    }

    for (room, slots) in rooms {
        // Occupancy proxies erase the identity needed for pair-specific sharing.
        if slots.values().flatten().any(|&s| input.sections[s].room_shares.iter().any(|&(r, _)| r == room)) {
            let mut users: Vec<_> = slots.into_values().flatten().collect();
            users.sort_unstable();
            users.dedup();
            encode_room_pairs(input, encoding, room, &users)?;
            continue;
        }
        let mut occupancies: Vec<(usize, SectionBlock, i32)> = Vec::new();
        for ((slot, block), mut sections) in slots {
            sections.sort_unstable();
            sections.dedup();
            let occupancy = encoding.new_var();

            // Distinct overlapping slots cannot both be occupied in this room.
            for &(other_slot, other_block, other_occupancy) in &occupancies {
                if block.overlaps(other_block) && input.time_slot_conflicts[slot][other_slot] {
                    encoding.add_clause(vec![-occupancy, -other_occupancy]);
                }
            }
            occupancies.push((slot, block, occupancy));

            // Each section using this room and slot forces the shared occupancy.
            for (index, &section) in sections.iter().enumerate() {
                let room_var = encoding.section_room_vars[&(section, room)];
                let time_var = encoding.section_time_vars[&(section, slot)];
                encoding.add_clause(vec![-time_var, -room_var, occupancy]);

                // A shared occupancy bit cannot distinguish two users of the same slot.
                if input.time_slot_conflicts[slot][slot] {
                    for &other in &sections[index + 1..] {
                        if !input.sections[section].hard_conflicts.contains(&other) {
                            let other_time = encoding.section_time_vars[&(other, slot)];
                            let other_room = encoding.section_room_vars[&(other, room)];
                            encoding.add_clause(vec![-time_var, -room_var, -other_time, -other_room]);
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

// The complete problem has already failed at priority zero. Search
// increasing omission budgets, then close the gap to the smallest feasible
// count. Only hard constraints participate, regardless of soft SAT hints.
#[cfg(feature = "worker")]
pub(crate) fn maximize_coverage(
    config: &SatOpts,
    input: &Input,
    pins: &PlacementPins,
    rooms: &RestrictedRooms,
    stop: &AtomicBool,
    probe: &dyn Fn(SatProbe),
    mut checkpoint: impl FnMut(&mut Schedule, bool) -> Result<()>,
) -> Result<()> {
    let prepared = PreparedCnf::coverage(input, config, pins, rooms)?;
    let count = prepared.hallpass_count(0);
    let mut lower = 1;
    let mut upper = count + 1;
    let mut bound = 1;
    let mut best = None;
    while lower < upper {
        if stop.load(Ordering::Relaxed) {
            return err("Coverage interrupted");
        }
        let mut limit = Score::new();
        limit.levels[0] = ScoreLevel::try_from(bound)?;
        let encoding = prepared.instance(&limit, 0);
        probe(SatProbe {
            priority: 0,
            hallpasses: limit.levels[0],
            variables: encoding.last_var,
            clauses: encoding.clauses.len(),
        });
        match encoding.solve_interruptible(config.kissat, Some(stop))? {
            Some(model) => {
                let mut schedule = decode_solution(input, &encoding, &model)?;
                upper = schedule
                    .placements
                    .iter()
                    .enumerate()
                    .filter(|(i, p)| {
                        p.time_slot.is_none()
                            && !input.is_contained(*i)
                            && !pins.contains_key(i)
                            && !input.sections[*i].time_slots.is_empty()
                    })
                    .count();
                if upper < lower || upper > bound {
                    return err("Inconsistent coverage model");
                }
                if upper > lower {
                    checkpoint(&mut schedule, false)?;
                }
                best = Some(schedule);
            }
            None => lower = bound + 1,
        }
        bound = if best.is_some() { lower.midpoint(upper) } else { (bound * 2).min(count) };
    }
    let mut best = best.ok_or("No feasible partial placement with the current pins")?;
    checkpoint(&mut best, true)
}

// Decode a SAT solution into a schedule.
fn decode_solution(input: &Input, encoding: &Encoding, model: &HashSet<i32>) -> Result<Schedule> {
    // Create reverse lookup tables to find section/room and section/time from var
    let var_to_section_room: HashMap<i32, (usize, usize)> =
        encoding.section_room_vars.iter().map(|(&k, &v)| (v, k)).collect();
    let var_to_section_time: HashMap<i32, (usize, usize)> =
        encoding.section_time_vars.iter().map(|(&k, &v)| (v, k)).collect();

    let mut section_to_room: HashMap<usize, usize> = HashMap::new();
    let mut section_to_time_slot: HashMap<usize, usize> = HashMap::new();

    // Process all positive variable assignments
    for &var in model {
        if var <= 0 {
            continue;
        }

        if let Some(&(section, room)) = var_to_section_room.get(&var) {
            section_to_room.insert(section, room);
        } else if let Some(&(section, time_slot)) = var_to_section_time.get(&var) {
            section_to_time_slot.insert(section, time_slot);
        }
    }

    // build the schedule
    let mut schedule = Schedule::new(input);

    // place each section
    for (&section, &time_slot) in &section_to_time_slot {
        if input.is_contained(section) {
            continue;
        }
        let paired = input.partner(section).map(|p| section_to_time_slot[&p.other]);
        let room = section_to_room.get(&section).copied();

        // use move_section so constraints are checked and scores are computed
        let _log = move_section(input, &mut schedule, section, TimeChoice { slot: time_slot, paired }, &room);
    }

    Ok(schedule)
}

// Preserve the model's reported violations independently of placement decoding.
fn model_problems(encoding: &Encoding, model: &HashSet<i32>) -> Vec<(u8, String)> {
    model.iter().filter(|&&var| var > 0).filter_map(|var| encoding.problems.get(var).cloned()).collect()
}

// Compare scores only when the current priority's allowed count is established.
fn verify_solution_score(
    input: &Input,
    schedule: &Schedule,
    mut problems: Vec<(u8, String)>,
    priority: u8,
    fixed_unplaced: ScoreLevel,
) {
    // Verify that the schedule score matches our expectation
    let mut expected_score = Score::new();
    expected_score.levels[LEVEL_FOR_UNPLACED_SECTION as usize] = fixed_unplaced;
    for (priority, _) in &problems {
        expected_score += *priority;
    }

    // Compare the schedule score with our expected score
    let mut found_score = schedule.score;
    for elt in &mut found_score.levels[(priority + 1) as usize..] {
        *elt = 0;
    }
    if found_score != expected_score {
        println!("\nSchedule score doesn't match expected score from problems up to priority {}", priority);
        println!("  Schedule score:  {}", found_score);
        {
            let mut lst: Vec<(u8, String)> = Vec::new();
            for penalty_list in &schedule.penalties {
                for penalty in penalty_list {
                    lst.push(penalty.get_score_message(input, schedule));
                }
            }
            lst.sort_unstable_by(|a, b| if a.0 != b.0 { a.0.cmp(&b.0) } else { a.1.cmp(&b.1) });
            for (p, msg) in lst {
                if p > priority {
                    continue;
                }
                println!("      {p:2}: {msg}");
            }
        }
        println!("  Expected score:  {}", expected_score);
        {
            problems.sort_unstable_by(|a, b| if a.0 != b.0 { a.0.cmp(&b.0) } else { a.1.cmp(&b.1) });
            for (p, msg) in problems {
                println!("      {p:2}: {msg}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HardInfeasible, PlacementPins, RestrictedRooms, SatCriteria, SatOpts, generate_schedule,
        generate_scoped_schedule,
    };
    use crate::MinimumHallpasses;
    use crate::options::Search;
    use crate::solver::Schedule;

    #[test]
    fn binary_search_certifies_empty_levels_and_rejects_excess_hints() {
        let input = crate::input::Input {
            term_name: String::new(),
            rooms: vec![],
            time_slots: vec![],
            faculty: vec![],
            sections: vec![],
            criteria: vec![],
            section_blocks: Vec::new(),
            partners: Vec::new(),
            #[cfg(feature = "search")]
            restricted_rooms: Default::default(),
            time_slot_conflicts: vec![],
        };
        let criteria = SatCriteria::new();
        let mut limits = crate::score::Score::new();
        let config = SatOpts::default();
        let mut run = super::SatRun::new(
            &config,
            &input,
            &criteria,
            &super::PlacementPins::new(),
            &super::RestrictedRooms::new(),
        )
        .unwrap();
        let mut saves = 0;
        let result = super::solve_binary(&input, &mut run, 0, &mut limits, |schedule| {
            saves += 1;
            assert!(schedule.optimum_score_prefix.is_empty());
            Ok(())
        })
        .unwrap();
        assert!(result.is_some());
        assert_eq!(saves, 1);
        assert_eq!(limits.levels[1], 0);
        assert_eq!(run.timings.len(), 1);
        assert_eq!(run.timings[0].result, "SAT");
        assert!(!config.sat_timings);
        let config = SatOpts { minimum_hallpasses: MinimumHallpasses::parse("1:1").unwrap(), ..SatOpts::default() };
        let mut run = super::SatRun::new(
            &config,
            &input,
            &criteria,
            &super::PlacementPins::new(),
            &super::RestrictedRooms::new(),
        )
        .unwrap();
        assert!(super::solve_binary(&input, &mut run, 1, &mut limits, |_| Ok(())).is_err());
    }

    #[test]
    fn linear_search_rejects_a_hint_above_the_encoded_count() {
        let config = SatOpts {
            search: Search::Linear,
            minimum_hallpasses: MinimumHallpasses::parse("1:2").unwrap(),
            ..SatOpts::default()
        };
        let error = generate_schedule(&config, &probe_input(1, 1), |_, _| Ok(())).err().unwrap();
        assert_eq!(error.to_string(), "Minimum hallpass count 2 exceeds the 1 hallpass at priority level 1");
    }

    #[test]
    fn successful_hint_breaks_the_proof_but_failed_hint_preserves_it() {
        let input = probe_input(3, 2);
        for search in [Search::Linear, Search::Binary] {
            for (hint, prefix) in [("1:2", &[0][..]), ("1:1", &[0, 2][..])] {
                let config = SatOpts {
                    search,
                    minimum_hallpasses: MinimumHallpasses::parse(hint).unwrap(),
                    ..SatOpts::default()
                };
                let mut published = Vec::new();
                let schedule = generate_schedule(&config, &input, |candidate, _| {
                    published.clone_from(&candidate.optimum_score_prefix);
                    Ok(())
                })
                .unwrap();
                assert_eq!(schedule.score.levels[1], 2);
                assert_eq!(schedule.optimum_score_prefix, prefix);
                assert_eq!(published, prefix);
            }
        }
    }

    #[test]
    fn rejected_timetables_are_excluded_across_probes_without_claiming_hard_infeasibility() {
        let mut input = probe_input(1, 0);
        input.criteria.remove(0);
        input.sections[0].criteria = vec![0];
        let mut rejected = 0;
        let mut filter = |schedule: &Schedule| {
            if schedule.placements[0].time_slot == Some(0) {
                rejected += 1;
                return Ok(false);
            }
            Ok(true)
        };
        let result = generate_scoped_schedule(
            &SatOpts::default(),
            &input,
            &PlacementPins::new(),
            &RestrictedRooms::new(),
            None,
            Some(&mut filter),
            |_, _| Ok(()),
        )
        .unwrap();
        assert_eq!(result.placements[0].time_slot, Some(1));
        assert_eq!(result.optimum_score_prefix, [0, 1]);
        assert_eq!(rejected, 1);

        let mut seen = Vec::new();
        let mut reject_all = |schedule: &Schedule| {
            seen.push(schedule.placements[0].time_slot.unwrap());
            Ok(false)
        };
        let error = generate_scoped_schedule(
            &SatOpts::default(),
            &input,
            &PlacementPins::new(),
            &RestrictedRooms::new(),
            None,
            Some(&mut reject_all),
            |_, _| Ok(()),
        )
        .err()
        .unwrap();
        seen.sort_unstable();
        assert_eq!(seen, [0, 1]);
        assert!(!error.is::<HardInfeasible>());
        assert!(error.to_string().contains("candidate acceptance"));
    }

    // A hard preference fixes the section at slot zero. Soft preferences at
    // that slot are unavoidable; preferences at slot one supply unused capacity.
    fn probe_input(count: usize, optimum: usize) -> crate::input::Input {
        use crate::input::TimeSlotWithPriority;
        use crate::score::Criterion;
        let mut input = crate::shared_day_off_tests::input();
        input.faculty.clear();
        input.sections.truncate(1);
        let section = &mut input.sections[0];
        section.rooms.clear();
        section.faculty.clear();
        section.neighbors.clear();
        section.time_slots.truncate(2);
        section.criteria = (0..=count).collect();
        input.criteria = (0..=count)
            .map(|i| Criterion::TimeSlotPreference {
                section: 0,
                time_slots_with_priorities: vec![TimeSlotWithPriority {
                    time_slot: usize::from(i == 0 || i > optimum),
                    priority: u8::from(i != 0),
                }],
            })
            .collect();
        input
    }

    #[test]
    fn scoped_solve_preserves_one_placed_and_one_unplaced_peer() {
        let mut input = probe_input(1, 0);
        input.criteria.clear();
        input.sections[0].criteria.clear();
        input.sections[0].hard_conflicts.clear();
        let mut peer = input.sections[0].clone();
        peer.name = "Pinned unplaced".into();
        input.sections.push(peer);
        let mut movable = input.sections[0].clone();
        movable.name = "Movable".into();
        input.sections.push(movable);
        let pins = [(0, (Some(0), None)), (1, (None, None))].into();
        let schedule = super::generate_scoped_schedule(
            &SatOpts::default(),
            &input,
            &pins,
            &super::RestrictedRooms::new(),
            None,
            None,
            |_, _| Ok(()),
        )
        .unwrap();
        assert_eq!(schedule.placements[0].time_slot, Some(0));
        assert_eq!(schedule.placements[1].time_slot, None);
        assert!(schedule.placements[2].time_slot.is_some());
        assert_eq!(schedule.score.levels[0], 1);
        assert_eq!(schedule.optimum_score_prefix, [1]);
    }

    #[test]
    fn unplaceable_section_cannot_incur_a_room_penalty() {
        use crate::input::{Room, RoomWithOptionalPriority, RoomWithPriority};
        use crate::score::Criterion;

        let mut input = probe_input(1, 0);
        input.rooms = vec![Room { name: "Lab".into() }];
        let section = &mut input.sections[0];
        section.time_slots.clear();
        section.rooms = vec![RoomWithOptionalPriority { room: 0, priority: None }];
        section.criteria = vec![0];
        input.criteria = vec![Criterion::RoomPreference {
            section: 0,
            rooms_with_priorities: vec![RoomWithPriority { room: 0, priority: 10 }],
        }];
        let schedule = super::generate_schedule(&SatOpts::default(), &input, |_, _| Ok(())).unwrap();
        assert_eq!(schedule.placements[0].time_slot, None);
        assert_eq!(schedule.placements[0].room, None);
        assert_eq!(schedule.score.levels[0], 1);
        assert_eq!(schedule.optimum_score_prefix.len(), 11);
        assert_eq!(schedule.optimum_score_prefix[10], 0);
    }

    #[test]
    fn searches_find_every_boundary_and_respect_minimums() {
        // Cover odd widths and minima above the true optimum without depending on chosen models.
        for count in [1, 15, 16, 17, 32] {
            for optimum in 0..=count {
                for minimum in [0, count / 2] {
                    let input = probe_input(count, optimum);
                    let criteria = SatCriteria::from_input(&input).unwrap();
                    for search in [Search::Linear, Search::Binary] {
                        let config = SatOpts {
                            search,
                            minimum_hallpasses: MinimumHallpasses::parse(&format!("1:{minimum}")).unwrap(),
                            ..SatOpts::default()
                        };
                        let mut run = super::SatRun::new(
                            &config,
                            &input,
                            &criteria,
                            &super::PlacementPins::new(),
                            &super::RestrictedRooms::new(),
                        )
                        .unwrap();
                        let mut limits = crate::score::Score::new();
                        let result = if search == Search::Linear {
                            super::solve_at_priority_level(&input, &mut run, 1, &mut limits)
                        } else {
                            super::solve_binary(&input, &mut run, 1, &mut limits, |schedule| {
                                assert_eq!(schedule.optimum_score_prefix, vec![0]);
                                Ok(())
                            })
                        }
                        .unwrap()
                        .unwrap();
                        assert_eq!(limits.levels[1], optimum.max(minimum) as crate::score::ScoreLevel);
                        assert_eq!(result.score.levels[1], optimum as crate::score::ScoreLevel);
                    }
                }
            }
        }
    }

    #[test]
    fn binary_probes_default_zero_and_explicit_minimum_first() {
        for (optimum, minimum, expected_first, expected_second) in
            [(0, None, 0, None), (3, None, 0, Some(16)), (3, Some(2), 2, Some(17)), (3, Some(4), 4, None)]
        {
            let input = probe_input(32, optimum);
            let criteria = SatCriteria::from_input(&input).unwrap();
            let config = SatOpts {
                search: Search::Binary,
                minimum_hallpasses: minimum
                    .map(|value| MinimumHallpasses::parse(&format!("1:{value}")).unwrap())
                    .unwrap_or_default(),
                ..SatOpts::default()
            };
            let mut run = super::SatRun::new(
                &config,
                &input,
                &criteria,
                &super::PlacementPins::new(),
                &super::RestrictedRooms::new(),
            )
            .unwrap();
            let mut limits = crate::score::Score::new();
            super::solve_binary(&input, &mut run, 1, &mut limits, |_| Ok(())).unwrap().unwrap();
            let probes: Vec<_> = run.timings.iter().map(|t| t.allowed).collect();
            assert_eq!(probes.first(), Some(&expected_first));
            assert_eq!(probes.get(1), expected_second.as_ref());
            assert_eq!(limits.levels[1], optimum.max(minimum.unwrap_or(0)) as crate::score::ScoreLevel);
        }
    }

    #[test]
    fn binary_reuses_the_feasible_ceiling_when_the_last_probe_is_unsat() {
        let input = probe_input(32, 4);
        let criteria = SatCriteria::from_input(&input).unwrap();
        let config = SatOpts { search: crate::Search::Binary, ..SatOpts::default() };
        let mut run = super::SatRun::new(
            &config,
            &input,
            &criteria,
            &super::PlacementPins::new(),
            &super::RestrictedRooms::new(),
        )
        .unwrap();
        let mut limits = crate::score::Score::new();
        let mut saved_scores = Vec::new();
        let schedule = super::solve_binary(&input, &mut run, 1, &mut limits, |schedule| {
            saved_scores.push(schedule.score.levels[1]);
            Ok(())
        })
        .unwrap()
        .unwrap();

        let probes: Vec<_> = run.timings.iter().map(|t| (t.allowed, t.result)).collect();
        assert_eq!(probes, [(0, "UNSAT"), (16, "SAT"), (8, "SAT"), (4, "SAT"), (2, "UNSAT"), (3, "UNSAT")]);
        assert_eq!(saved_scores, [4, 4, 4]);
        assert_eq!(limits.levels[1], 4);
        assert_eq!(schedule.score.levels[1], 4);
    }

    #[test]
    fn binary_handles_hard_constraints_infeasible_bounds_and_save_errors() {
        let mut input = probe_input(1, 0);
        let config = SatOpts { search: Search::Binary, ..SatOpts::default() };
        let criteria = SatCriteria::from_input(&input).unwrap();
        let mut limits = crate::score::Score::new();
        let mut run = super::SatRun::new(
            &config,
            &input,
            &criteria,
            &super::PlacementPins::new(),
            &super::RestrictedRooms::new(),
        )
        .unwrap();
        super::solve_binary(&input, &mut run, 0, &mut limits, |_| Ok(())).unwrap().unwrap();
        assert_eq!(run.timings.len(), 1);
        assert_eq!(run.timings[0].allowed, 0);

        // Saving a feasible refinement must propagate failure immediately.
        let error =
            super::solve_binary(&input, &mut run, 1, &mut limits, |_| crate::error::err("save failed")).err().unwrap();
        assert_eq!(error.to_string(), "save failed");

        // Forbid the other available slot at priority zero as well. Even an
        // unrestricted soft budget cannot repair infeasible hard constraints.
        input.criteria.push(crate::score::Criterion::TimeSlotPreference {
            section: 0,
            time_slots_with_priorities: vec![crate::input::TimeSlotWithPriority { time_slot: 0, priority: 0 }],
        });
        input.sections[0].criteria.push(2);
        let criteria = SatCriteria::from_input(&input).unwrap();
        let mut run = super::SatRun::new(
            &config,
            &input,
            &criteria,
            &super::PlacementPins::new(),
            &super::RestrictedRooms::new(),
        )
        .unwrap();
        assert!(super::solve_binary(&input, &mut run, 0, &mut limits, |_| Ok(())).is_err());
        assert!(super::solve_binary(&input, &mut run, 1, &mut limits, |_| Ok(())).unwrap().is_none());
        assert_eq!(run.timings.last().unwrap().allowed, 1);
        assert_eq!(run.timings.last().unwrap().result, "UNSAT");
    }
}
