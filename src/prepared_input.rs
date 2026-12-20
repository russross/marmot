//! Decode natural-key snapshots into the shared scoring and solver representation.
use crate::input::{
    Days, Duration, Faculty, Input, Meeting, Partner, Room, RoomWithOptionalPriority, Time, TimeChoice, TimeSlot,
    TimeSlotWithOptionalPriority,
};
use crate::solver::{Schedule, move_section};
use crate::wire::{Assignment, Record, Snapshot, record::Value};
use prost::Message;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) type Error = Box<dyn std::error::Error + Send + Sync>;

// The worker and objective hash use exactly the same scheduling inputs.
pub(crate) fn objective_kind(kind: &[u8]) -> bool {
    matches!(
        kind,
        b"term"
            | b"room"
            | b"slot"
            | b"prepared_meeting"
            | b"prepared_preferences"
            | b"prepared_section_conflict"
            | b"prepared_anti_conflict"
    )
}

enum PreferenceSource {
    Effective,
    #[cfg(feature = "authorization")]
    Stated,
}

pub(crate) struct SolverSnapshot {
    pub(crate) input: Input,
    #[cfg(feature = "authorization")]
    pub(crate) deferred_preferences: BTreeSet<usize>,
    #[cfg(feature = "authorization")]
    pub(crate) preference_report: Option<String>,
    pub(crate) placement_exists: bool,
    pub(crate) metadata: Option<crate::wire::SolveMetadata>,
    pub(crate) invalid_assignments: BTreeSet<String>,
    pub(crate) assignments: BTreeMap<String, Assignment>,
}

impl SolverSnapshot {
    pub(crate) fn decode(snapshot: Snapshot) -> Result<Self, Error> {
        Self::convert(snapshot, PreferenceSource::Effective)
    }

    #[cfg(feature = "authorization")]
    pub(crate) fn for_rebucketing(snapshot: Snapshot) -> Result<Self, Error> {
        Self::convert(snapshot, PreferenceSource::Stated)
    }

    fn convert(snapshot: Snapshot, preferences_from: PreferenceSource) -> Result<Self, Error> {
        let mut term = None;
        let mut rooms = BTreeSet::new();
        let mut slots = BTreeMap::new();
        let mut sections = BTreeMap::new();
        let mut assignments = BTreeMap::new();
        let mut placement_exists = false;
        let mut metadata = None;
        let mut invalid_assignments = BTreeSet::new();
        let mut conflicts = Vec::new();
        let mut anti_conflicts = Vec::new();
        let mut preferences = Vec::new();
        // Read the prepared domains from the same snapshot as the placement.
        for leaf in snapshot.leaves {
            let path = leaf.path.ok_or("missing snapshot path")?;
            let kind = path.keys.first().ok_or("empty snapshot path")?.as_slice();
            if !objective_kind(kind)
                && !matches!(kind, b"placement" | b"assignment" | b"diagnostic" | b"prepared_solve_metadata")
            {
                continue;
            }
            match Record::decode(leaf.value.as_slice())?.value.ok_or("missing snapshot value")? {
                Value::Term(value) => term = Some(value.name),
                Value::Room(value) => {
                    rooms.insert(value.name);
                }
                Value::Slot(value) => {
                    slots.insert(value.name.clone(), value);
                }
                Value::PreparedMeeting(value) => {
                    sections.insert(value.code.clone(), value);
                }
                Value::Assignment(value) => {
                    assignments.insert(value.section.clone(), value);
                }
                Value::SectionConflict(conflict) => conflicts.push(conflict),
                Value::AntiConflict(rule) => anti_conflicts.push(rule),
                Value::Preferences(list) => preferences.push(list),
                Value::Meeting(_)
                | Value::SectionMeeting(_)
                | Value::Section(_)
                | Value::StudentGroup(_)
                | Value::ConflictGroup(_)
                | Value::Course(_)
                | Value::Department(_)
                | Value::Program(_)
                | Value::Building(_) => {}
                Value::Diagnostic(issue) => {
                    if matches!(issue.code.as_str(), "invalid_assignment" | "placement_conflict" | "hard_anti_conflict")
                    {
                        invalid_assignments.insert(issue.section);
                    }
                }
                Value::Placement(_) => placement_exists = true,
                Value::PlacementScore(_)
                | Value::PreparedJoin(_)
                | Value::PreferenceReport(_)
                | Value::SubmissionHistory(_)
                | Value::Authorization(_) => {}
                Value::SolveMetadata(value) => metadata = Some(value),
                Value::RoomTag(_) | Value::SlotTag(_) | Value::Faculty(_) | Value::Availability(_) => {}
            }
        }

        // Dense indices are local to this conversion. Use B-tree ordering so
        // the same snapshot always yields equivalent runtime inputs.
        let room_index = index(rooms.iter().map(String::as_str));
        let slot_index = index(slots.keys().map(String::as_str));
        let names: BTreeSet<_> = sections.values().flat_map(|section| section.faculty.iter().cloned()).collect();
        let faculty_index = index(names.iter().map(String::as_str));
        let mut faculty: Vec<_> = names.iter().map(|name| Faculty { name: name.clone(), sections: vec![] }).collect();
        let section_index = index(sections.keys().map(String::as_str));
        let mut runtime_sections = Vec::new();
        for section in sections.values() {
            let teachers: Vec<_> = section.faculty.iter().map(|name| faculty_index[name.as_str()]).collect();
            for &teacher in &teachers {
                if section.preference_faculty.contains(&faculty[teacher].name) {
                    faculty[teacher].sections.push(runtime_sections.len());
                }
            }
            let rooms = section
                .rooms
                .iter()
                .map(|name| {
                    room_index
                        .get(name.as_str())
                        .copied()
                        .map(|room| RoomWithOptionalPriority {
                            room,
                            priority: section
                                .room_penalties
                                .iter()
                                .find(|penalty| penalty.room == *name)
                                .map(|penalty| penalty.priority as u8),
                        })
                        .ok_or("unknown prepared room")
                })
                .collect::<Result<Vec<_>, _>>()?;
            let mut time_slots = section
                .slots
                .iter()
                .map(|name| {
                    slot_index
                        .get(name.as_str())
                        .copied()
                        .map(|time_slot| TimeSlotWithOptionalPriority { time_slot, priority: None })
                        .ok_or("unknown prepared time slot")
                })
                .collect::<Result<Vec<_>, _>>()?;
            // A required room with an empty domain makes this activity
            // unplaceable, even in the search engine's roomless convention.
            if section.requires_room && rooms.is_empty() {
                time_slots.clear();
            }
            runtime_sections.push(Meeting {
                name: section.code.clone(),
                credit_hours: section.credit_hours.map(crate::input::CreditHours::new),
                rooms,
                time_slots,
                faculty: teachers,
                reserves_room: section.reserves_room,
                room_shares: section
                    .room_shares
                    .iter()
                    .map(|share| {
                        let room = *room_index.get(share.room.as_str()).ok_or("unknown shared room")?;
                        let other = *section_index.get(share.other.as_str()).ok_or("unknown sharing meeting")?;
                        Ok((room, other))
                    })
                    .collect::<Result<Vec<_>, &'static str>>()?,
                hard_conflicts: vec![],
                criteria: vec![],
                neighbors: vec![],
            });
        }

        let mut criteria = Vec::new();
        for conflict in conflicts {
            if !conflict.first_meetings.is_empty() || !conflict.second_meetings.is_empty() {
                let resolve = |keys: Vec<String>| {
                    keys.into_iter()
                        .map(|key| section_index.get(key.as_str()).copied().ok_or("unknown conflict meeting"))
                        .collect::<Result<Vec<_>, _>>()
                };
                if conflict.first_meetings.is_empty() || conflict.second_meetings.is_empty() || conflict.priority == 0 {
                    return Err("invalid offering conflict".into());
                }
                criteria.push(crate::score::Criterion::OfferingConflict {
                    priority: u8::try_from(conflict.priority)?,
                    first: resolve(conflict.first_meetings)?,
                    second: resolve(conflict.second_meetings)?,
                });
                continue;
            }
            let first = *section_index.get(conflict.first.as_str()).ok_or("unknown first conflict section")?;
            let second = *section_index.get(conflict.second.as_str()).ok_or("unknown second conflict section")?;
            if conflict.priority == 0 {
                runtime_sections[first].hard_conflicts.push(second);
                runtime_sections[second].hard_conflicts.push(first);
            } else {
                criteria.push(crate::score::Criterion::SoftConflict {
                    priority: u8::try_from(conflict.priority)?,
                    sections: [first, second],
                });
            }
        }
        for rule in anti_conflicts {
            let single = *section_index.get(rule.section.as_str()).ok_or("unknown anti-conflict section")?;
            let group = rule
                .sections
                .iter()
                .map(|name| section_index.get(name.as_str()).copied().ok_or("unknown anti-conflict target"))
                .collect::<Result<Vec<_>, _>>()?;
            criteria.push(crate::score::Criterion::AntiConflict {
                priority: u8::try_from(rule.priority)?,
                single,
                group,
            });
        }

        for section in &mut runtime_sections {
            section.hard_conflicts.sort_unstable();
            section.hard_conflicts.dedup();
        }
        let time_slots = slots
            .values()
            .map(|slot| {
                Ok(TimeSlot {
                    name: slot.name.clone(),
                    days: Days { days: u8::try_from(slot.days)? },
                    start_time: Time::new(u16::try_from(slot.start)?),
                    duration: Duration::new(u16::try_from(slot.duration)?),
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let time_slot_conflicts = slots
            .values()
            .map(|a| {
                slots
                    .values()
                    .map(|b| a.days & b.days != 0 && a.start < b.start + b.duration && b.start < a.start + a.duration)
                    .collect()
            })
            .collect();
        let mut partners = Vec::new();
        for (short, m) in sections.values().enumerate() {
            if let Some(code) = &m.contained_by {
                let long = *section_index.get(code.as_str()).ok_or("missing containing meeting")?;
                partners.resize(sections.len(), None);
                if long == short || partners[short].is_some() || partners[long].is_some() {
                    return Err("invalid containment graph".into());
                }
                partners[short] = Some(Partner { other: long, short: true });
                partners[long] = Some(Partner { other: short, short: false });
            }
        }
        let mut input = Input {
            partners,
            term_name: term.ok_or("server has no term")?,
            rooms: rooms.into_iter().map(|name| Room { name }).collect(),
            time_slots,
            faculty,
            section_blocks: Input::derive_section_blocks(sections.values().map(|section| section.owner.as_str())),
            sections: runtime_sections,
            criteria,
            #[cfg(feature = "search")]
            restricted_rooms: Default::default(),
            time_slot_conflicts,
        };
        use crate::faculty_preferences::merge_shared_day_off_preferences;
        let (_deferred, _report) = match preferences_from {
            PreferenceSource::Effective => {
                crate::remote_preferences::add_preferences(&mut input, &preferences, |_, request| {
                    request
                        .effective_priority
                        .map(u8::try_from)
                        .transpose()
                        .map_err(|_| "effective preference priority out of range")
                })
                .map_err(|error| error.to_string())?;
                merge_shared_day_off_preferences(&mut input.criteria).map_err(|error| error.to_string())?;
                crate::preparation::group_interval_preferences(&mut input);
                (BTreeSet::<usize>::new(), None::<String>)
            }
            #[cfg(feature = "authorization")]
            PreferenceSource::Stated => {
                crate::remote_preferences::add_preferences(&mut input, &preferences, |priority, _| Ok(Some(priority)))
                    .map_err(|error| error.to_string())?;
                crate::faculty_preferences::rebalance_prepared_preferences(&mut input)
                    .map_err(|error| error.to_string())?
            }
        };
        crate::preparation::compute_neighbors(&mut input.sections, &input.criteria);
        Ok(Self {
            input,
            #[cfg(feature = "authorization")]
            deferred_preferences: _deferred,
            #[cfg(feature = "authorization")]
            preference_report: _report,
            placement_exists,
            metadata,
            invalid_assignments,
            assignments,
        })
    }

    #[cfg(feature = "reports")]
    pub(crate) fn active_schedule(&self) -> Result<Schedule, Error> {
        if !self.placement_exists {
            return Err("there is no active placement".into());
        }
        self.schedule()
    }

    pub(crate) fn schedule(&self) -> Result<Schedule, Error> {
        let input = &self.input;
        let slots = index(input.time_slots.iter().map(|slot| slot.name.as_str()));
        let rooms = index(input.rooms.iter().map(|room| room.name.as_str()));
        let mut schedule = Schedule::new(input);
        for (section, item) in input.sections.iter().enumerate() {
            if input.is_contained(section) {
                continue;
            }
            if let Some(assignment) = self.assignments.get(&item.name)
                && !self.invalid_assignments.contains(&item.name)
            {
                let time = *slots.get(assignment.slot.as_str()).ok_or("unknown assignment time slot")?;
                let room = assignment
                    .room
                    .as_deref()
                    .map(|name| rooms.get(name).copied().ok_or("unknown assignment room"))
                    .transpose()?;
                let paired = if let Some(p) = input.partner(section) {
                    let other = &input.sections[p.other].name;
                    let mate = self.assignments.get(other).ok_or("missing joined assignment")?;
                    let t = *slots.get(mate.slot.as_str()).ok_or("invalid contained slot")?;
                    if !input.compatible(t, time)
                        || mate.room != assignment.room
                        || self.invalid_assignments.contains(other)
                    {
                        return Err("inconsistent joined assignment".into());
                    }
                    Some(t)
                } else {
                    None
                };
                move_section(input, &mut schedule, section, TimeChoice { slot: time, paired }, &room);
            }
        }
        if let Some(metadata) = &self.metadata {
            schedule.optimum_score_prefix = metadata
                .optimum_score_prefix
                .iter()
                .map(|&count| crate::score::ScoreLevel::try_from(count))
                .collect::<Result<Vec<_>, _>>()?;
        }
        Ok(schedule)
    }
}

pub(crate) fn index<'a>(names: impl IntoIterator<Item = &'a str>) -> BTreeMap<&'a str, usize> {
    names.into_iter().enumerate().map(|(index, name)| (name, index)).collect()
}

/// Export the existing viewer's room grid with the common scorer's penalties.
#[cfg(feature = "reports")]
pub(crate) fn write_viewer(
    snapshot: &Snapshot,
    source: &SolverSnapshot,
    mut out: impl std::io::Write,
) -> Result<(), Error> {
    use serde_json::json;

    let schedule = source.active_schedule()?;
    let input = &source.input;
    let mut listings = BTreeMap::new();
    for leaf in &snapshot.leaves {
        if leaf.path.as_ref().is_some_and(|path| path.keys.first().is_some_and(|key| key == b"prepared_meeting"))
            && let Some(Value::PreparedMeeting(activity)) = Record::decode(leaf.value.as_slice())?.value
        {
            listings.insert(activity.code, activity.listings);
        }
    }

    // The viewer's room grid requires both room and time. Score against the
    // full projected schedule before selecting the meetings displayed there.
    let mut problems = vec![Vec::new(); input.sections.len()];
    for penalty in schedule.penalties.iter().flatten() {
        let (priority, message) = penalty.get_score_message(input, &schedule);
        for section in penalty.get_sections(input) {
            problems[section].push(json!({ "score": priority, "message": message }));
        }
    }
    let rows: Vec<_> = input
        .sections
        .iter()
        .zip(&schedule.placements)
        .enumerate()
        .filter_map(|(index, (section, placement))| {
            let slot = &input.time_slots[placement.time_slot?];
            let days: String = "MTWRFSU"
                .chars()
                .enumerate()
                .filter_map(|(i, day)| (slot.days.days & (1 << i) != 0).then_some(day))
                .collect();
            let time = format!(
                "{days}{:02}{:02}+{}",
                slot.start_time.minutes / 60,
                slot.start_time.minutes % 60,
                slot.duration.minutes,
            );
            let room = &input.rooms[placement.room?].name;
            let names: Vec<_> = std::iter::once(&section.name)
                .chain(listings.get(&section.name).into_iter().flatten().filter(|name| {
                    **name != section.name && Some(name.as_str()) != section.name.rsplit_once('.').map(|(base, _)| base)
                }))
                .collect();
            let prefixes: BTreeSet<_> =
                names.iter().map(|name| name.split_whitespace().next().unwrap_or(name)).collect();
            let instructors: Vec<_> = section.faculty.iter().map(|&index| &input.faculty[index].name).collect();
            Some(json!({
                "names": names, "prefixes": prefixes, "instructors": instructors,
                "is_placed": true, "room": room, "time_slot": time, "problems": problems[index],
            }))
        })
        .collect();
    write!(out, "window.placement = ")?;
    serde_json::to_writer_pretty(&mut out, &rows)?;
    writeln!(out, ";")?;
    Ok(())
}
