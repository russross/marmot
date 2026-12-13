//! The optional reviewed eligibility precondition for placement edits.
use super::{CommitError, Published, Records, decode, input_path, invalid};
use crate::merkle::Tree;
use crate::prepared_input::SolverSnapshot;
use crate::score::{Criterion, CriterionDomain};
use crate::wire::record::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn digest(records: &Records, prepared: &Published, moved: &BTreeSet<&str>) -> Result<Vec<u8>, CommitError> {
    let values = records
        .iter()
        .filter(|(key, _)| key.as_slice() != b"solve_metadata")
        .map(|(key, bytes)| Ok((key.clone(), decode(bytes)?)))
        .collect::<Result<BTreeMap<_, _>, CommitError>>()?;
    let mut related: BTreeSet<&str> = moved.clone();
    let mut links = BTreeMap::<&str, Vec<&str>>::new();
    for value in values.values() {
        if let Value::Section(section) = value {
            for linked in [&section.primary_section, &section.meeting_of, &section.shared_from]
                .into_iter()
                .flatten()
                .chain(section.overlaps.iter().map(|e| &e.other))
            {
                links.entry(&section.code).or_default().push(linked);
                links.entry(linked).or_default().push(&section.code);
            }
        }
    }
    let mut visit: Vec<_> = related.iter().copied().collect();
    while let Some(section) = visit.pop() {
        for &linked in links.get(section).into_iter().flatten() {
            if related.insert(linked) {
                visit.push(linked);
            }
        }
    }
    let centers = related.clone();
    let source = SolverSnapshot::decode(prepared.snapshot().clone()).map_err(|error| invalid(error.to_string()))?;
    let input = &source.input;
    let affected: BTreeSet<_> = input
        .sections
        .iter()
        .enumerate()
        .filter_map(|(index, section)| related.contains(section.name.as_str()).then_some(index))
        .collect();
    let mut owners = BTreeSet::new();
    for criterion in &input.criteria {
        let domain = criterion.placement_domain();
        if !domain.iter().any(|index| affected.contains(index)) {
            continue;
        }
        related.extend(domain.iter().map(|&index| input.sections[index].name.as_str()));
        match criterion {
            Criterion::OwnedFacultyPreference(preference) => {
                owners.insert(input.faculty[preference.faculty].name.as_str());
            }
            Criterion::FacultyPreference { faculty, .. } => {
                owners.insert(input.faculty[*faculty].name.as_str());
            }
            Criterion::SharedDayOffPreference { faculty, .. } => {
                owners.extend(faculty.iter().map(|&index| input.faculty[index].name.as_str()));
            }
            _ => {}
        }
    }
    for index in affected {
        related.extend(input.sections[index].hard_conflicts.iter().map(|&index| input.sections[index].name.as_str()));
    }
    let mut keys = BTreeSet::from([b"term".to_vec()]);
    let mut add_section = |section: &crate::wire::Section| {
        keys.insert(format!("section/{}", section.code).into_bytes());
        for faculty in &section.faculty {
            keys.insert(format!("availability/{faculty}").into_bytes());
        }
        for (kind, entries) in [
            ("room", &section.rooms),
            ("slot", &section.slots),
            ("room_tag", &section.room_tags),
            ("slot_tag", &section.slot_tags),
        ] {
            keys.extend(entries.iter().map(|name| format!("{kind}/{name}").into_bytes()));
        }
    };
    for section in &related {
        if let Some(Value::Section(section)) = values.get(format!("section/{section}").as_bytes()) {
            add_section(section);
        }
    }
    let mut leaves = Vec::new();
    for leaf in &prepared.snapshot().leaves {
        let Some(path) = &leaf.path else { continue };
        if path.keys.first().is_some_and(|key| key == b"prepared_section")
            && let Value::Section(section) = decode(&leaf.value)?
            && related.contains(section.code.as_str())
        {
            add_section(&section);
            leaves.push((path.keys.clone(), leaf.value.clone()));
        }
    }
    for leaf in &prepared.snapshot().leaves {
        let Some(path) = &leaf.path else { continue };
        if !matches!(
            path.keys.first().map(Vec::as_slice),
            Some(b"prepared_section_conflict" | b"prepared_anti_conflict" | b"prepared_preferences")
        ) {
            continue;
        }
        let incident = match decode(&leaf.value)? {
            Value::SectionConflict(rule) => {
                centers.contains(rule.first.as_str())
                    || centers.contains(rule.second.as_str())
                    || rule.first_meetings.iter().chain(&rule.second_meetings).any(|s| centers.contains(s.as_str()))
            }
            Value::AntiConflict(rule) => {
                centers.contains(rule.section.as_str())
                    || rule.sections.iter().any(|section| centers.contains(section.as_str()))
            }
            Value::Preferences(list) => owners.contains(list.faculty.as_str()),
            _ => false,
        };
        if incident {
            leaves.push((path.keys.clone(), leaf.value.clone()));
        }
    }
    keys.extend(related.iter().map(|section| format!("assignment/{section}").into_bytes()));
    for key in keys {
        if let Some(value) = records.get(&key) {
            leaves.push((input_path(&key), value.clone()));
        }
    }
    Ok(Tree::build(leaves).map_err(invalid)?.root().to_vec())
}
