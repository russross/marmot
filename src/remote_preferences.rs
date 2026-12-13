//! Translate prepared faculty requests into solver criteria.
use crate::input::{Days, Duration, Input, SectionBlock};
use crate::score::{Criterion, FacultyPreference, FacultyPreferenceKind as Kind};
use crate::wire::{FacultyPreference as WirePreference, FacultyPreferenceList, PreferenceKind as Request};
use std::collections::{BTreeMap, BTreeSet};

pub fn add_preferences(
    input: &mut Input,
    lists: &[FacultyPreferenceList],
    priority_for: impl Fn(u8, &WirePreference) -> Result<Option<u8>, &'static str>,
) -> crate::error::Result<()> {
    let faculty: BTreeMap<_, _> =
        input.faculty.iter().enumerate().map(|(index, item)| (item.name.as_str(), index)).collect();
    let sections: BTreeMap<_, _> =
        input.sections.iter().enumerate().map(|(index, item)| (item.name.as_str(), index)).collect();
    let by_name: BTreeMap<_, _> = lists.iter().map(|list| (list.faculty.as_str(), list)).collect();
    let mut criteria = Vec::new();
    for list in lists {
        let Some(&owner) = faculty.get(list.faculty.as_str()) else { continue };
        let taught = &input.faculty[owner].sections;
        let days = Days { days: list.days as u8 };
        let gap = Duration::new(50);
        if taught.is_empty() || taught.iter().any(|&section| input.sections[section].time_slots.is_empty()) {
            continue;
        }

        // Scalar settings were last-wins in the standalone loader. Keep
        // every authored request for editing, but score only the active one.
        let mut last_scalar = [None; 4];
        for (position, request) in list.requests.iter().enumerate() {
            if let Some(setting) = scalar_setting(request.kind()) {
                last_scalar[setting] = Some(position);
            }
        }
        for (position, request) in list.requests.iter().enumerate() {
            if scalar_setting(request.kind()).is_some_and(|setting| last_scalar[setting] != Some(position)) {
                continue;
            }
            let stated_priority = 10 + position as u8;
            let Some(priority) = priority_for(stated_priority, request)? else { continue };
            let make = |kind, sections| {
                Criterion::OwnedFacultyPreference(FacultyPreference {
                    faculty: owner,
                    sections,
                    stated_priority,
                    priority,
                    kind,
                })
            };
            let threshold = Duration::new(request.minutes.unwrap_or_default() as u16);
            let selected = request
                .meetings
                .iter()
                .filter_map(|key| sections.get(key.as_str()).copied())
                .filter(|s| taught.contains(s));
            let kinds = match Request::try_from(request.kind) {
                Ok(Request::WantADayOff) => vec![Kind::DaysOff { days_to_check: days, desired: 1 }],
                Ok(Request::DoNotWantADayOff) => vec![Kind::DaysOff { days_to_check: days, desired: 0 }],
                Ok(Request::WantSameDayOffAs) => {
                    let Some(partner) = request.other_faculty.as_deref() else { continue };
                    let Some(&other) = faculty.get(partner) else { continue };
                    let reciprocal = by_name.get(partner).is_some_and(|peer| {
                        peer.days == list.days
                            && peer.requests.iter().any(|request| {
                                request.kind == Request::WantSameDayOffAs as i32
                                    && request.other_faculty.as_deref() == Some(&list.faculty)
                            })
                    });
                    if !reciprocal
                        || input.faculty[other].sections.is_empty()
                        || input.faculty[other]
                            .sections
                            .iter()
                            .any(|&section| input.sections[section].time_slots.is_empty())
                    {
                        continue;
                    }
                    vec![Kind::SameDayOffAs { other_faculty: other, days_to_check: days }]
                }
                Ok(Request::WantClassesEvenlySpreadAcrossDays) => vec![Kind::EvenlySpread { days_to_check: days }],
                Ok(Request::WantBackToBackClassesInTheSameRoom) => {
                    vec![Kind::NoRoomSwitch { days_to_check: days, max_gap: gap }]
                }
                Ok(Request::WantClassesPackedIntoAsFewRoomsAsPossible) => {
                    if input.spans_blocks(taught.iter().copied()) {
                        let targets = SectionBlock::HALVES.map(|half| {
                            minimum_room_target(
                                input,
                                taught.iter().copied().filter(|&section| half.overlaps(input.block(section))),
                            )
                        });
                        if targets.iter().all(|&(limit, upper)| limit == 0 || upper <= limit) {
                            continue;
                        }
                        vec![Kind::TooManyRoomsInBlocks { limits: targets.map(|(limit, _)| limit) }]
                    } else {
                        let (desired_max_rooms, upper) = minimum_room_target(input, taught.iter().copied());
                        if desired_max_rooms == 0 || upper <= desired_max_rooms {
                            continue;
                        }
                        vec![Kind::TooManyRooms { desired_max_rooms }]
                    }
                }
                Ok(Request::AvoidTimeSlot) => taught
                    .iter()
                    .filter_map(|&section| {
                        let time_slots: Vec<_> = input.sections[section]
                            .time_slots
                            .iter()
                            .filter_map(|option| {
                                (Some(input.time_slots[option.time_slot].name.as_str()) == request.slot.as_deref())
                                    .then_some(option.time_slot)
                            })
                            .collect();
                        (!time_slots.is_empty()).then_some(Kind::AvoidTimeSlots { section, time_slots })
                    })
                    .collect(),
                Ok(Request::AvoidSectionInRooms) => selected
                    .filter_map(|section| {
                        let rooms: Vec<_> = input.sections[section]
                            .rooms
                            .iter()
                            .filter_map(|option| {
                                request
                                    .targets
                                    .binary_search(&input.rooms[option.room].name)
                                    .is_ok()
                                    .then_some(option.room)
                            })
                            .collect();
                        (!rooms.is_empty()).then_some(Kind::AvoidRooms { section, rooms })
                    })
                    .collect(),
                Ok(Request::AvoidSectionInTimeSlots) => selected
                    .filter_map(|section| {
                        let time_slots: Vec<_> = input.sections[section]
                            .time_slots
                            .iter()
                            .filter_map(|option| {
                                request
                                    .targets
                                    .binary_search(&input.time_slots[option.time_slot].name)
                                    .is_ok()
                                    .then_some(option.time_slot)
                            })
                            .collect();
                        (!time_slots.is_empty()).then_some(Kind::AvoidTimeSlots { section, time_slots })
                    })
                    .collect(),
                Ok(Request::UseSameTimePattern) => {
                    let sections: Vec<_> =
                        request.targets.iter().filter_map(|key| sections.get(key.as_str()).copied()).collect();
                    if sections.len() < 2 {
                        continue;
                    }
                    vec![Kind::TimePatternMatch { sections }]
                }
                Ok(Request::AvoidGapBetweenClassClustersShorterThan) => {
                    vec![Kind::GapTooShort { days_to_check: days, duration: threshold, max_gap: gap }]
                }
                Ok(Request::AvoidGapBetweenClassClustersLongerThan) => {
                    vec![Kind::GapTooLong { days_to_check: days, duration: threshold, max_gap: gap }]
                }
                Ok(Request::AvoidClassClusterShorterThan) => {
                    vec![Kind::ClusterTooShort { days_to_check: days, duration: threshold, max_gap: gap }]
                }
                Ok(Request::AvoidClassClusterLongerThan) => {
                    vec![Kind::ClusterTooLong { days_to_check: days, duration: threshold, max_gap: gap }]
                }
                _ => continue,
            };

            // Store the placements read by each rule. The entropy sampler
            // obtains the owner roster independently.
            for kind in kinds {
                if !applicable(input, taught, &kind) {
                    continue;
                }
                let affected = match &kind {
                    Kind::AvoidRooms { section, .. } | Kind::AvoidTimeSlots { section, .. } => vec![*section],
                    Kind::TimePatternMatch { sections } => sections.clone(),
                    Kind::SameDayOffAs { other_faculty, .. } => taught
                        .iter()
                        .chain(&input.faculty[*other_faculty].sections)
                        .copied()
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .collect(),
                    _ => taught.clone(),
                };
                criteria.push(make(kind, affected));
            }
        }
    }
    input.criteria.extend(criteria);
    Ok(())
}

// In a partial schedule a penalty can already apply. Look for the meetings
// needed to incur it without requiring a complete local or global timetable.
fn applicable(input: &Input, taught: &[usize], kind: &Kind) -> bool {
    let days = match *kind {
        Kind::DaysOff { days_to_check, .. } => return !days_to_check.is_empty(),
        Kind::SameDayOffAs { days_to_check, .. } => return days_to_check.len() >= 2,
        Kind::TimePatternMatch { ref sections } => {
            return sections.iter().enumerate().any(|(index, &a)| {
                sections[..index].iter().any(|&b| {
                    input.block(a).overlaps(input.block(b))
                        && input.sections[a].time_slots.iter().any(|x| {
                            let x = &input.time_slots[x.time_slot];
                            input.sections[b].time_slots.iter().any(|y| {
                                let y = &input.time_slots[y.time_slot];
                                x.days.len() != y.days.len() || x.duration != y.duration
                            })
                        })
                })
            });
        }
        Kind::EvenlySpread { days_to_check } => return can_spread_unevenly(input, taught, days_to_check),
        Kind::NoRoomSwitch { days_to_check, .. }
        | Kind::GapTooShort { days_to_check, .. }
        | Kind::GapTooLong { days_to_check, .. }
        | Kind::ClusterTooShort { days_to_check, .. }
        | Kind::ClusterTooLong { days_to_check, .. } => days_to_check,
        _ => return true,
    };
    let options = || {
        taught.iter().flat_map(|&section| {
            input.sections[section].time_slots.iter().map(move |choice| (section, &input.time_slots[choice.time_slot]))
        })
    };
    for (a, x) in options() {
        let checked = x.days.intersect(&days);
        if checked.is_empty() {
            continue;
        }
        if matches!(*kind, Kind::ClusterTooLong {duration, ..} if x.duration > duration) {
            return true;
        }
        for (b, y) in options() {
            let end = x.start_time + x.duration;
            if end > y.start_time
                || a == b
                || !input.block(a).overlaps(input.block(b))
                || checked.intersect(&y.days).is_empty()
            {
                continue;
            }
            let gap = y.start_time - end;
            let possible = match *kind {
                Kind::NoRoomSwitch { max_gap, .. } => {
                    let first = &input.sections[a].rooms;
                    let second = &input.sections[b].rooms;
                    gap <= max_gap
                        && (first.len() > 1 || second.len() > 1)
                        && first.iter().any(|r| r.priority.is_none() && second.contains(r))
                }
                Kind::GapTooShort { duration, max_gap, .. } => gap > max_gap && gap < duration,
                Kind::GapTooLong { duration, max_gap, .. } => gap > max_gap && gap > duration,
                // One short cluster per day is waived.
                Kind::ClusterTooShort { duration, max_gap, .. } => {
                    gap > max_gap && x.duration < duration && y.duration < duration
                }
                // Intermediate classes might bridge the gap.
                Kind::ClusterTooLong { duration, max_gap, .. } => {
                    (gap <= max_gap || taught.len() > 2) && y.start_time + y.duration - x.start_time > duration
                }
                _ => unreachable!(),
            };
            if possible {
                return true;
            }
        }
    }
    false
}

// A difference of two between nonempty days requires three classes on
// one day, at least two of which do not meet on the lighter day.
fn can_spread_unevenly(input: &Input, taught: &[usize], days: Days) -> bool {
    if taught.len() < 3 || days.len() < 2 {
        return false;
    }
    for half in SectionBlock::HALVES {
        let mut options = Vec::new();
        let mut available = 0;
        for &section in taught.iter().filter(|&&s| half.overlaps(input.block(s))) {
            for choice in &input.sections[section].time_slots {
                let slot = &input.time_slots[choice.time_slot];
                let mask = slot.days.days & days.days;
                if mask != 0 {
                    options.push((slot.start_time, slot.start_time + slot.duration, section, mask));
                    available |= mask;
                }
            }
        }
        options.sort_unstable();
        for (j, &(start, end, b, db)) in options.iter().enumerate() {
            for &(_, before, a, da) in &options[..j] {
                if before > start || a == b || da & db == 0 {
                    continue;
                }
                for &(after, _, c, dc) in &options[j + 1..] {
                    if after < end || c == a || c == b || da & db & dc == 0 {
                        continue;
                    }
                    let shared_by_two = (da & db) | (da & dc) | (db & dc);
                    let possible = if taught.len() == 3 { da | db | dc } else { available };
                    if possible & !shared_by_two != 0 {
                        return true;
                    }
                }
            }
        }
        if taught.iter().all(|&s| input.block(s) == SectionBlock::Full) {
            break;
        }
    }
    false
}

fn scalar_setting(request: Request) -> Option<usize> {
    match request {
        Request::WantADayOff | Request::DoNotWantADayOff => Some(0),
        Request::WantClassesEvenlySpreadAcrossDays => Some(1),
        Request::WantBackToBackClassesInTheSameRoom => Some(2),
        Request::WantClassesPackedIntoAsFewRoomsAsPossible => Some(3),
        _ => None,
    }
}

fn minimum_room_target(input: &Input, sections: impl Iterator<Item = usize> + Clone) -> (usize, usize) {
    let options: BTreeSet<_> = sections
        .clone()
        .flat_map(|section| &input.sections[section].rooms)
        .filter(|room| room.priority.is_none())
        .map(|room| room.room)
        .collect();
    let room_count =
        sections.clone().flat_map(|s| &input.sections[s].rooms).map(|r| r.room).collect::<BTreeSet<_>>().len();
    let domains: Vec<Vec<usize>> = sections
        .filter_map(|section| {
            let rooms = &input.sections[section].rooms;
            rooms
                .iter()
                .any(|room| room.priority.is_none())
                .then(|| rooms.iter().filter(|room| options.contains(&room.room)).map(|room| room.room).collect())
        })
        .collect();
    (minimum_rooms(&domains), domains.len().min(room_count))
}

fn minimum_rooms(domains: &[Vec<usize>]) -> usize {
    fn visit(domains: &[Vec<usize>], chosen: &mut BTreeSet<usize>, best: &mut usize) {
        if chosen.len() >= *best {
            return;
        }
        let Some(domain) = domains.iter().find(|domain| domain.iter().all(|room| !chosen.contains(room))) else {
            *best = chosen.len();
            return;
        };
        for &room in domain {
            chosen.insert(room);
            visit(domains, chosen, best);
            chosen.remove(&room);
        }
    }
    let mut best = domains.len();
    visit(domains, &mut BTreeSet::new(), &mut best);
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Time;
    use crate::score::CriterionDomain;
    use crate::shared_day_off_tests::owned_input;

    #[test]
    fn inactive_requests_keep_their_positions_and_can_become_applicable() {
        let mut input = owned_input();
        input.criteria.clear();
        let lists = [FacultyPreferenceList {
            faculty: "A".into(),
            days: 3,
            requests: [
                Request::WantClassesEvenlySpreadAcrossDays,
                Request::WantBackToBackClassesInTheSameRoom,
                Request::WantClassesPackedIntoAsFewRoomsAsPossible,
                Request::WantADayOff,
            ]
            .map(|kind| WirePreference { kind: kind.into(), ..Default::default() })
            .to_vec(),
        }];
        for s in &mut input.sections {
            s.rooms.truncate(1);
        }
        add_preferences(&mut input, &lists, |rank, _| Ok(Some(rank))).unwrap();
        assert_eq!(input.criteria.len(), 1);
        assert!(matches!(&input.criteria[0],Criterion::OwnedFacultyPreference(p) if p.stated_priority==13));
        input.criteria.clear();
        input.faculty[0].sections.push(2);
        input.time_slots[0].days = Days::parse("MT").unwrap();
        for t in &mut input.time_slots[1..] {
            t.days = Days::parse("M").unwrap();
        }
        assert!(!can_spread_unevenly(&input, &[0, 1, 2], Days::parse("MT").unwrap()));
        input.time_slots[1].start_time = Time::new(600);
        input.time_slots[2].start_time = Time::new(660);
        add_preferences(&mut input, &lists, |rank, _| Ok(Some(rank))).unwrap();
        assert_eq!(input.criteria.len(), 2);
        assert!(matches!(&input.criteria[0],Criterion::OwnedFacultyPreference(p) if p.stated_priority==10));
        input.section_blocks = vec![SectionBlock::A, SectionBlock::B, SectionBlock::Full, SectionBlock::Full];
        assert!(!can_spread_unevenly(&input, &[0, 1, 2], Days::parse("MT").unwrap()));
    }

    #[test]
    fn reciprocal_requests_read_both_rosters_before_merging() {
        let mut input = owned_input();
        input.criteria.clear();
        let lists = [("A", "B"), ("B", "A")].map(|(faculty, partner)| FacultyPreferenceList {
            faculty: faculty.into(),
            days: 3,
            requests: vec![WirePreference {
                kind: Request::WantSameDayOffAs.into(),
                other_faculty: Some(partner.into()),
                ..Default::default()
            }],
        });

        add_preferences(&mut input, &lists, |rank, _| Ok(Some(rank))).unwrap();
        assert_eq!(input.criteria.len(), 2);
        for (owner, rule) in input.criteria.iter().enumerate() {
            assert_eq!(rule.placement_domain(), [0, 1, 2, 3]);
            assert_eq!(rule.balancing_domain(&input), input.faculty[owner].sections);
        }
    }
}
