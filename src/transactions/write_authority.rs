//! Authorize explicit edits and effects on effective placements and room domains.
use super::{Change, CommitError, Records, shared_participants};
use super::{Rename, decode, invalid, prepare, published_score};
use crate::authorization::{
    Action, GrantBook, GrantScope, RecordResource, changed_facets, record_key, record_resource, scope_resource,
};
use crate::prepared_input::SolverSnapshot;
use crate::published::Published;
use crate::score::check_personal_placement;
use crate::solver::Schedule;
use crate::wire::record::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct CommitAuthority<'a> {
    pub book: &'a GrantBook,
    pub actor: &'a str,
    pub college_admin: bool,
    pub term: &'a str,
}

pub(super) struct PlacementChanges<'a> {
    pub assignments: &'a BTreeSet<&'a str>,
    pub policy_renames: &'a [(String, String)],
    pub renames: &'a [Rename],
    pub personal: bool,
    pub baseline: Option<&'a Published>,
    pub enforce_scores: bool,
}

impl CommitAuthority<'_> {
    fn check(&self, action: Action, resource: &RecordResource) -> Result<(), CommitError> {
        self.book
            .allows(self.actor, self.college_admin, action, resource.in_term(self.term))
            .map_err(invalid)?
            .then_some(())
            .ok_or_else(|| CommitError::ActionDenied { action, resource: resource.key.clone() })
    }

    fn check_placement(&self, resource: &RecordResource) -> Result<bool, CommitError> {
        if self
            .book
            .allows(self.actor, self.college_admin, Action::Placement, resource.in_term(self.term))
            .map_err(invalid)?
        {
            return Ok(false);
        }
        if resource.key.starts_with("assignment/")
            && resource.instructors.iter().any(|instructor| instructor == self.actor)
            && self
                .book
                .allows(self.actor, self.college_admin, Action::PersonalPlacement, resource.in_term(self.term))
                .map_err(invalid)?
        {
            return Ok(true);
        }
        Err(CommitError::ActionDenied { action: Action::Placement, resource: resource.key.clone() })
    }

    fn check_facet(&self, base: &Records, action: Action, resource: &RecordResource) -> Result<bool, CommitError> {
        if action == Action::Placement {
            return self.check_placement(resource);
        }
        if action == Action::FacultyPreferences {
            let resource = resource.in_term(self.term);
            if self.book.allows(self.actor, self.college_admin, action, resource).map_err(invalid)? {
                return Ok(false);
            }
            let sections = base.iter().filter_map(|(key, bytes)| {
                if key.starts_with(b"section/")
                    && let Ok(Value::Section(mut section)) = decode(bytes)
                {
                    if let Some(parent) = &section.meeting_of {
                        let record = base.get(format!("section/{parent}").as_bytes())?;
                        let Value::Section(listing) = decode(record).ok()? else { return None };
                        section.faculty = listing.faculty;
                    }
                    Some(section)
                } else {
                    None
                }
            });
            if self.book.allows_personal_preferences(self.actor, resource, sections).map_err(invalid)? {
                return Ok(true);
            }
        }
        self.check(action, resource)?;
        Ok(false)
    }

    pub(super) fn explicit(
        &self,
        base: &Records,
        next: &Records,
        changes: &[Change],
        renames: &[(String, String)],
        implicit_renames: &[(String, String)],
    ) -> Result<bool, CommitError> {
        let renamed: BTreeMap<_, _> = renames.iter().map(|(old, new)| (old.as_bytes(), new.as_bytes())).collect();
        let destinations: BTreeSet<_> = renamed.values().copied().collect();
        let mut personal = false;
        let participants = if self.college_admin { BTreeMap::new() } else { shared_participants(next)? };
        for change in changes {
            let key = change.key.as_slice();
            if destinations.contains(key) {
                continue;
            }
            let before = change.before.as_deref().map(decode).transpose()?;
            // Use the explicit after-value for facets and the final graph
            // for ownership, including moves caused by simultaneous edits.
            let after_key = renamed.get(key).copied().unwrap_or(key);
            let after = if after_key == key {
                change.after.as_deref()
            } else {
                changes.iter().find(|change| change.key == after_key).and_then(|change| change.after.as_deref())
            }
            .map(decode)
            .transpose()?;
            let actions = changed_facets(before.as_ref(), after.as_ref());
            if actions.is_empty() {
                continue;
            }
            let source = before.as_ref().map(|value| self.resource(base, value)).transpose()?;
            let final_key = renamed_key(after_key, implicit_renames);
            let after_final = if after.is_some() {
                Some(decode(next.get(final_key).ok_or_else(|| invalid("missing destination record after rename"))?)?)
            } else {
                None
            };
            let destination = after_final
                .as_ref()
                .map(|value| self.resource(next, value))
                .transpose()?
                .map(|resource| prior_resource(resource, renames, implicit_renames));
            for action in actions {
                if let Some(resource) = &source {
                    personal |= self.check_facet(base, action, resource)?;
                }
                if let Some(resource) = &destination
                    && source.as_ref().is_none_or(|old| old.department != resource.department)
                {
                    personal |= self.check_facet(base, action, resource)?;
                }
                if let Some(Value::Section(s)) = &after_final
                    && let Some(linked) = participants.get(&s.code)
                    && matches!(
                        action,
                        Action::SectionRoomOptions
                            | Action::SectionTimeOptions
                            | Action::SectionRoster
                            | Action::SectionListings
                    )
                {
                    for member in linked {
                        let target = self.target(next, format!("section/{member}"))?;
                        self.check(action, &prior_resource(target, renames, implicit_renames))?;
                    }
                }
                if action == Action::SectionRoomOptions && !self.college_admin {
                    let old_rooms = specified_rooms(base, before.as_ref())?;
                    for room in specified_rooms(next, after_final.as_ref())? {
                        let target = self.target(next, format!("room/{room}"))?;
                        let target = prior_resource(target, renames, implicit_renames);
                        let prior_name = target.key.strip_prefix("room/").expect("room resource key");
                        if !old_rooms.contains(prior_name) {
                            self.check(Action::SpecifyRoom, &target)?;
                        }
                    }
                }
                if action == Action::SlotGroup && !self.college_admin {
                    self.check_slot_group_dependents(
                        base,
                        next,
                        before.as_ref(),
                        after_final.as_ref(),
                        renames,
                        implicit_renames,
                    )?;
                }
                if action == Action::SectionListings && !self.college_admin {
                    check_listing_targets(self, base, before.as_ref(), &[], &[])?;
                    check_listing_targets(self, next, after_final.as_ref(), renames, implicit_renames)?;
                }
            }
        }
        if personal {
            for change in changes {
                if change.key.strip_prefix(b"preferences/") == Some(self.actor.as_bytes()) {
                    continue;
                }
                let section = change.key.strip_prefix(b"assignment/").ok_or(CommitError::Forbidden)?;
                let code = std::str::from_utf8(section).map_err(|_| invalid("invalid assignment key"))?;
                if !self.target(base, format!("assignment/{code}"))?.instructors.iter().any(|f| f == self.actor) {
                    return Err(CommitError::Forbidden);
                }
            }
        }
        Ok(personal)
    }

    fn check_slot_group_dependents(
        &self,
        base: &Records,
        next: &Records,
        before: Option<&Value>,
        after: Option<&Value>,
        renames: &[(String, String)],
        implicit_renames: &[(String, String)],
    ) -> Result<(), CommitError> {
        let old = match before {
            Some(Value::SlotTag(tag)) => Some(tag),
            _ => None,
        };
        let new = match after {
            Some(Value::SlotTag(tag)) => Some(tag),
            _ => None,
        };
        // A pure identity rename cascades its references. A membership edit
        // also changes the time options selected by its existing consumers.
        if old.zip(new).is_some_and(|(old, new)| {
            old.slots.iter().cloned().collect::<BTreeSet<_>>()
                == new
                    .slots
                    .iter()
                    .map(|slot| {
                        let key = format!("slot/{slot}");
                        prior_key(&key, renames, implicit_renames).strip_prefix("slot/").expect("slot key").to_owned()
                    })
                    .collect()
                && (old.name == new.name
                    || (!base.contains_key(format!("slot/{}", old.name).as_bytes())
                        && !next.contains_key(format!("slot/{}", new.name).as_bytes())))
        }) {
            return Ok(());
        }
        for (records, name, destination) in
            [(base, old.map(|tag| &tag.name), false), (next, new.map(|tag| &tag.name), true)]
        {
            let Some(name) = name else { continue };
            for (key, bytes) in records {
                if !key.starts_with(b"section/") {
                    continue;
                }
                let value = decode(bytes)?;
                if matches!(&value, Value::Section(section) if section.slot_tags.contains(name)) {
                    let mut resource = self.resource(records, &value)?;
                    if destination {
                        resource = prior_resource(resource, renames, implicit_renames);
                    }
                    self.check(Action::SectionTimeOptions, &resource)?;
                }
            }
        }
        Ok(())
    }

    fn resource(&self, records: &Records, value: &Value) -> Result<RecordResource, CommitError> {
        let key = record_key(value).ok_or_else(|| invalid("unknown editable record"))?;
        if self.college_admin {
            // College authority is term-wide, including obsolete assignments
            // whose originating section no longer exists.
            return Ok(RecordResource { key, ..Default::default() });
        }
        record_resource(value, |key| records.get(key.as_bytes()).and_then(|encoded| decode(encoded).ok()))
            .map_err(invalid)
    }

    fn target(&self, records: &Records, key: String) -> Result<RecordResource, CommitError> {
        scope_resource(&GrantScope::Resource(key), |key| {
            records.get(key.as_bytes()).and_then(|encoded| decode(encoded).ok())
        })
        .map_err(invalid)
    }

    pub(super) fn effects(
        &self,
        base: &Records,
        records: &Records,
        next: &Published,
        changes: PlacementChanges<'_>,
    ) -> Result<(), CommitError> {
        let PlacementChanges { assignments, policy_renames, renames, personal, baseline, enforce_scores } = changes;
        if self.college_admin {
            return Ok(());
        }
        let previous = prepare(base, &BTreeSet::new())?;
        let old = SolverSnapshot::decode(previous.snapshot().clone()).map_err(|error| invalid(error.to_string()))?;
        let new = SolverSnapshot::decode(next.snapshot().clone()).map_err(|error| invalid(error.to_string()))?;
        if personal
            && enforce_scores
            && let Some(baseline) = baseline
        {
            let source =
                SolverSnapshot::decode(baseline.snapshot().clone()).map_err(|error| invalid(error.to_string()))?;
            let actor = source
                .input
                .faculty
                .iter()
                .position(|faculty| faculty.name == self.actor)
                .ok_or(CommitError::Forbidden)?;
            let before = source.schedule().map_err(|error| invalid(error.to_string()))?;
            let after = new.schedule().map_err(|error| invalid(error.to_string()))?;
            check_personal_placement(&before, &after, actor).map_err(CommitError::PersonalScore)?;
        }
        let mut old_to_new = BTreeMap::new();
        for (old, new) in policy_renames {
            if let (Some(old), Some(new)) = (old.strip_prefix("section/"), new.strip_prefix("section/")) {
                old_to_new.insert(old, new);
            }
        }
        let previous_members = shared_participants(base)?;
        let members = shared_participants(records)?;
        let mut old_effective = BTreeMap::new();
        for (code, assignment) in old.assignments.iter().filter(|(code, _)| !old.invalid_assignments.contains(*code)) {
            let mut assignment = assignment.clone();
            if let Some(new) = old_to_new.get(code.as_str()) {
                assignment.section = (*new).to_owned();
            }
            for rename in renames {
                match rename {
                    Rename::Room(old, new) if assignment.room.as_ref() == Some(old) => {
                        assignment.room = Some(new.clone())
                    }
                    Rename::Slot(old, new) if &assignment.slot == old => assignment.slot.clone_from(new),
                    _ => {}
                }
            }
            old_effective.insert(assignment.section.clone(), (code, assignment));
        }
        let new_effective: BTreeMap<_, _> =
            new.assignments.iter().filter(|(code, _)| !new.invalid_assignments.contains(*code)).collect();
        for code in old_effective.keys().chain(new_effective.keys().copied()).collect::<BTreeSet<_>>() {
            let before = old_effective.get(code);
            let after = new_effective.get(code).copied();
            if before.map(|(_, assignment)| assignment) == after {
                continue;
            }
            if let Some((source, _)) = before {
                for member in previous_members.get(source.as_str()).into_iter().flatten() {
                    let resource = self.target(base, format!("assignment/{member}"))?;
                    if personal {
                        self.check_placement(&resource)?;
                    } else {
                        self.check(Action::Placement, &resource)?;
                    }
                }
                let target = self.target(base, format!("assignment/{source}"))?;
                if personal {
                    self.check_placement(&target)?;
                } else {
                    self.check(Action::Placement, &target)?;
                }
            }
            if let Some(after) = after {
                for member in members.get(code.as_str()).into_iter().flatten() {
                    let resource =
                        prior_resource(self.target(records, format!("assignment/{member}"))?, policy_renames, &[]);
                    if personal {
                        self.check_placement(&resource)?;
                    } else {
                        self.check(Action::Placement, &resource)?;
                    }
                }
                let target = prior_resource(self.target(records, format!("assignment/{code}"))?, policy_renames, &[]);
                if personal {
                    self.check_placement(&target)?;
                } else {
                    self.check(Action::Placement, &target)?;
                }
                if let Some(room) = &after.room {
                    let room = prior_resource(self.target(records, format!("room/{room}"))?, policy_renames, &[]);
                    self.check(Action::PlaceInRoom, &room)?;
                }
            }
            if !assignments.contains(code.as_str())
                && before.is_none_or(|(original, _)| !assignments.contains(original.as_str()))
            {
                return Err(invalid(format!("placement change for {code} must be explicit")));
            }
        }
        check_room_options(self, base, records, &old, &new, &old_to_new, policy_renames)?;
        let protected = self.book.protected_score_prefix();
        if enforce_scores && protected > 0 && (old.placement_exists || new.placement_exists) {
            let score = |source: &SolverSnapshot, published: &Published| {
                if source.placement_exists {
                    published_score(published)
                } else {
                    Ok(Schedule::new(&source.input).score.levels.map(i32::from).to_vec())
                }
            };
            let before = if self.book.protect_placement_only {
                let Some(baseline) = baseline else {
                    return Ok(());
                };
                published_score(baseline)?
            } else {
                score(&old, &previous)?
            };
            let after = score(&new, next)?;
            protect_score(&before[..protected], &after[..protected])?;
        }
        Ok(())
    }
}

fn renamed_key<'a>(key: &'a [u8], renames: &'a [(String, String)]) -> &'a [u8] {
    renames.iter().find_map(|(old, new)| (old.as_bytes() == key).then_some(new.as_bytes())).unwrap_or(key)
}

fn prior_key<'a>(key: &'a str, explicit: &'a [(String, String)], implicit: &'a [(String, String)]) -> &'a str {
    [implicit, explicit].into_iter().fold(key, |key, renames| {
        renames.iter().find_map(|(old, new)| (new == key).then_some(old.as_str())).unwrap_or(key)
    })
}

fn prior_resource(
    mut resource: RecordResource,
    explicit: &[(String, String)],
    implicit: &[(String, String)],
) -> RecordResource {
    if explicit.is_empty() && implicit.is_empty() {
        return resource;
    }
    resource.key = prior_key(&resource.key, explicit, implicit).to_owned();
    if let Some(department) = &mut resource.department
        && let Some((old, _)) = explicit.iter().find(|(_, new)| new.strip_prefix("department/") == Some(department))
        && let Some(old) = old.strip_prefix("department/")
    {
        *department = old.to_owned();
    }
    resource
}

fn protect_score(before: &[i32], after: &[i32]) -> Result<(), CommitError> {
    if let Some((priority, (&before, &after))) =
        before.iter().zip(after).enumerate().find(|(_, (before, after))| before != after)
        && after > before
    {
        return Err(CommitError::ProtectedScore { priority, before, after });
    }
    Ok(())
}

fn specified_rooms(records: &Records, value: Option<&Value>) -> Result<BTreeSet<String>, CommitError> {
    let Some(Value::Section(section)) = value else { return Ok(BTreeSet::new()) };
    let mut rooms: BTreeSet<_> = section.rooms.iter().cloned().collect();
    for tag in &section.room_tags {
        if let Some(bytes) = records.get(format!("room_tag/{tag}").as_bytes())
            && let Value::RoomTag(tag) = decode(bytes)?
        {
            rooms.extend(tag.rooms);
        }
    }
    Ok(rooms)
}

fn check_listing_targets(
    authority: &CommitAuthority<'_>,
    records: &Records,
    value: Option<&Value>,
    explicit: &[(String, String)],
    implicit: &[(String, String)],
) -> Result<(), CommitError> {
    if let Some(Value::Section(section)) = value {
        for primary in [&section.primary_section, &section.meeting_of, &section.shared_from]
            .into_iter()
            .flatten()
            .chain(section.overlaps.iter().map(|e| &e.other))
        {
            let resource = authority.target(records, format!("section/{primary}"))?;
            authority.check(Action::SectionListings, &prior_resource(resource, explicit, implicit))?;
        }
    }
    Ok(())
}

fn check_room_options(
    authority: &CommitAuthority<'_>,
    base: &Records,
    records: &Records,
    old: &SolverSnapshot,
    new: &SolverSnapshot,
    old_to_new: &BTreeMap<&str, &str>,
    renames: &[(String, String)],
) -> Result<(), CommitError> {
    let mut old_rooms = BTreeMap::new();
    for section in &old.input.sections {
        let code = old_to_new.get(section.name.as_str()).copied().unwrap_or(&section.name);
        let rooms =
            section
                .rooms
                .iter()
                .map(|room| {
                    let name = &old.input.rooms[room.room].name;
                    renames
                        .iter()
                        .find_map(|(old, new)| {
                            if old.strip_prefix("room/") == Some(name) { new.strip_prefix("room/") } else { None }
                        })
                        .unwrap_or(name)
                })
                .collect::<BTreeSet<_>>();
        old_rooms.insert(code, (section.name.as_str(), rooms));
    }
    for section in &new.input.sections {
        let previous = old_rooms.get(section.name.as_str());
        let rooms: BTreeSet<_> = section.rooms.iter().map(|room| new.input.rooms[room.room].name.as_str()).collect();
        if let Some((source, previous_rooms)) = previous {
            if previous_rooms != &rooms {
                let target = authority.target(records, format!("section/{}", section.name))?;
                let destination = prior_resource(target, renames, &[]);
                let original = authority.target(base, format!("section/{source}"))?;
                authority.check(Action::SectionRoomOptions, &original)?;
                if original.department != destination.department {
                    authority.check(Action::SectionRoomOptions, &destination)?;
                }
            }
            for room in rooms.difference(previous_rooms) {
                let target = authority.target(records, format!("room/{room}"))?;
                authority.check(Action::SpecifyRoom, &prior_resource(target, renames, &[]))?;
            }
        } else if !rooms.is_empty() {
            let target = authority.target(records, format!("section/{}", section.name))?;
            authority.check(Action::SectionRoomOptions, &prior_resource(target, renames, &[]))?;
            for room in rooms {
                let target = authority.target(records, format!("room/{room}"))?;
                authority.check(Action::SpecifyRoom, &prior_resource(target, renames, &[]))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{CommitError, protect_score};

    #[test]
    fn first_different_protected_priority_decides() {
        assert!(protect_score(&[0, 1, 0], &[0, 0, 100]).is_ok());
        assert!(matches!(
            protect_score(&[0, 0, 100], &[0, 1, 0]),
            Err(CommitError::ProtectedScore { priority: 1, before: 0, after: 1 })
        ));
        assert!(protect_score(&[0, 1], &[0, 1]).is_ok());
    }
}
