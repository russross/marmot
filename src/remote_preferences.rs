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
        if taught.iter().any(|&section| input.sections[section].time_slots.is_empty()) {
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
            let target = request.section.as_deref().and_then(|name| sections.get(name).copied());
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
                        if targets.iter().all(|&(limit, sections)| limit == 0 || sections <= limit) {
                            continue;
                        }
                        vec![Kind::TooManyRoomsInBlocks { limits: targets.map(|(limit, _)| limit) }]
                    } else {
                        let (desired_max_rooms, sections) = minimum_room_target(input, taught.iter().copied());
                        if desired_max_rooms == 0 || sections <= desired_max_rooms {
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
                Ok(Request::AvoidSectionInRooms) => {
                    let Some(section) = target.filter(|section| taught.contains(section)) else { continue };
                    let rooms: Vec<_> = input.sections[section]
                        .rooms
                        .iter()
                        .filter_map(|option| {
                            request.targets.binary_search(&input.rooms[option.room].name).is_ok().then_some(option.room)
                        })
                        .collect();
                    if rooms.is_empty() {
                        continue;
                    }
                    vec![Kind::AvoidRooms { section, rooms }]
                }
                Ok(Request::AvoidSectionInTimeSlots) => {
                    let Some(section) = target.filter(|section| taught.contains(section)) else { continue };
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
                    if time_slots.is_empty() {
                        continue;
                    }
                    vec![Kind::AvoidTimeSlots { section, time_slots }]
                }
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
    let domains: Vec<Vec<usize>> = sections
        .filter_map(|section| {
            let rooms = &input.sections[section].rooms;
            rooms
                .iter()
                .any(|room| room.priority.is_none())
                .then(|| rooms.iter().filter(|room| options.contains(&room.room)).map(|room| room.room).collect())
        })
        .collect();
    (minimum_rooms(&domains), domains.len())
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
    use crate::score::CriterionDomain;
    use crate::shared_day_off_tests::owned_input;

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
