//! Authorize explicit edits and effects on effective placements and room domains.
use super::meetings::split_key;
use super::{Change, CommitError, Records, shared_participants};
use super::{Rename, decode, invalid, prepare, published_score};
use crate::authorization::{
    Action, GrantBook, GrantScope, RecordResource, changed_facets, record_key, record_resource, scope_resource,
};
use crate::prepared_input::SolverSnapshot;
use crate::published::Published;
use crate::score::check_personal_placement;
use crate::solver::Schedule;
use crate::wire::Section;
use crate::wire::record::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct CommitAuthority<'a> {
    pub book: &'a GrantBook,
    pub limits: Option<&'a [String]>,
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
            .allows_limited(self.actor, self.college_admin, action, resource.in_term(self.term), self.limits)
            .map_err(invalid)?
            .then_some(())
            .ok_or_else(|| CommitError::ActionDenied { action, resource: resource.key.clone() })
    }

    fn check_room(
        &self,
        records: &Records,
        name: &str,
        owner: &RecordResource,
        target: &RecordResource,
    ) -> Result<(), CommitError> {
        self.check(Action::SpecifyRoom, target)?;
        let Some(bytes) = records.get(format!("room/{name}").as_bytes()) else {
            return Err(invalid("missing room"));
        };
        let Value::Room(room) = decode(bytes)? else {
            return Err(invalid("invalid room"));
        };
        let department = owner
            .manager
            .as_ref()
            .or(owner.department.as_ref())
            .ok_or_else(|| invalid("missing meeting department"))?;
        if !room.departments.is_empty() && !room.departments.contains(department) {
            self.check(Action::OverrideRoomAllocation, target)?;
        }
        Ok(())
    }

    fn check_placement(&self, resource: &RecordResource) -> Result<bool, CommitError> {
        let resource = self.book.committed_placement(resource);
        if self
            .book
            .allows_limited(self.actor, self.college_admin, Action::Placement, resource.in_term(self.term), self.limits)
            .map_err(invalid)?
        {
            return Ok(false);
        }
        if resource.key.starts_with("assignment/")
            && resource.instructors.iter().any(|instructor| instructor == self.actor)
            && self
                .book
                .allows_limited(
                    self.actor,
                    self.college_admin,
                    Action::PersonalPlacement,
                    resource.in_term(self.term),
                    self.limits,
                )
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
            if self
                .book
                .allows_limited(self.actor, self.college_admin, action, resource, self.limits)
                .map_err(invalid)?
            {
                return Ok(false);
            }
            let sections = base.keys().filter_map(|key| {
                let selector = std::str::from_utf8(key.strip_prefix(b"section_meeting/")?).ok()?;
                self.target(base, format!("assignment/{selector}")).ok()
            });
            if self.book.allows_limited_preferences(self.actor, resource, sections, self.limits).map_err(invalid)? {
                return Ok(true);
            }
        }
        self.check(action, resource)?;
        Ok(false)
    }

    fn teaching_changes(
        &self,
        base: &Records,
        next: &Records,
        old: Option<&Section>,
        new: &Section,
        renames: &[(String, String)],
    ) -> Result<bool, CommitError> {
        // Allocation edits belong to the faculty endpoint, including an explicit
        // share supplied with a new assignment. Removal ends the allocation.
        for name in &new.faculty {
            let previous = old.and_then(|s| s.allocations.iter().find(|a| a.faculty == *name));
            let proposed = new.allocations.iter().find(|a| a.faculty == *name);
            if previous == proposed {
                continue;
            }
            let key = format!("faculty/{name}");
            let assignment = old.and_then(|section| self.book.teaching_assignment(&section.code, name));
            if let Some(edge) = assignment {
                self.check(Action::EditAllocation, edge)?;
                if base.get(key.as_bytes()) == next.get(key.as_bytes()) {
                    continue;
                }
            } else if base.contains_key(key.as_bytes()) {
                self.check(Action::EditAllocation, &self.target(base, key.clone())?)?;
            }
            let destination =
                renames.iter().find(|(source, _)| *source == key).map_or(key, |(_, target)| target.clone());
            let resource = self.target(next, destination)?;
            self.check(Action::EditAllocation, &prior_resource(resource, renames, &[]))?;
        }
        // Faculty-side authority can only narrow the roster. A replacement
        // that adds anyone still needs section-side authority.
        let Some(old) = old else { return Ok(false) };
        if new.faculty.len() >= old.faculty.len() || new.faculty.iter().any(|name| !old.faculty.contains(name)) {
            return Ok(false);
        }
        for name in old.faculty.iter().filter(|n| !new.faculty.contains(n)) {
            let faculty = self.target(base, format!("faculty/{name}"))?;
            if !self
                .book
                .allows_limited(
                    self.actor,
                    self.college_admin,
                    Action::RemoveInstructor,
                    self.book.teaching_assignment(&old.code, name).unwrap_or(&faculty).in_term(self.term),
                    self.limits,
                )
                .map_err(invalid)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    // Binding existing components leaves their attendance, rosters and
    // authored options intact. Authority comes from the committed manager
    // or, for formation only, the proposed manager's committed department.
    fn manage_join(
        &self,
        base: &Records,
        next: &Records,
        code: &str,
        participants: &BTreeMap<String, Vec<String>>,
    ) -> Result<(), CommitError> {
        if self.college_admin {
            return Ok(());
        }
        let key = format!("meeting/{code}");
        if matches!(base.get(key.as_bytes()).map(|bytes| decode(bytes)).transpose()?,
            Some(Value::Meeting(old)) if old.join_id.is_some())
        {
            return self.check(Action::ManageMeetingJoin, &self.target(base, key)?);
        }
        let members = participants.get(code).ok_or(CommitError::Forbidden)?;
        let proposed = self.target(next, key)?;
        let manager = proposed.manager.or(proposed.department).ok_or(CommitError::Forbidden)?;
        let mut represented = false;
        for member in std::iter::once(code).chain(members.iter().map(String::as_str)) {
            let key = format!("section_meeting/{member}");
            if next.contains_key(key.as_bytes()) && self.target(next, key)?.department.as_ref() == Some(&manager) {
                represented = true;
                break;
            }
        }
        if !represented {
            return Err(CommitError::Forbidden);
        }
        self.check(Action::ManageMeetingJoin, &self.target(base, format!("department/{manager}"))?)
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
        let participants = shared_participants(next)?;
        // Recheck unchanged participation when its teaching roster or component changes.
        if !self.college_admin {
            let mut rosters = BTreeSet::new();
            let mut components = BTreeSet::new();
            for change in changes {
                let (Some(before), Some(after)) = (&change.before, &change.after) else { continue };
                match (decode(before)?, decode(after)?) {
                    (Value::Section(a), Value::Section(b)) if a.faculty != b.faculty => {
                        rosters.insert(b.code);
                    }
                    (Value::Meeting(a), Value::Meeting(b))
                        if a.schedule_type != b.schedule_type
                            || a.contact_hours != b.contact_hours
                            || a.additional_faculty != b.additional_faculty =>
                    {
                        components.insert(b.code);
                    }
                    _ => {}
                }
            }
            if !rosters.is_empty() || !components.is_empty() {
                for (key, bytes) in next {
                    if !key.starts_with(b"section_meeting/") {
                        continue;
                    }
                    let value = decode(bytes)?;
                    let Value::SectionMeeting(link) = &value else { continue };
                    if rosters.contains(split_key(&link.code)?.0) || components.contains(&link.meeting) {
                        for (action, target) in override_actions(&value, next)? {
                            self.check(action, &prior_resource(self.target(next, target)?, renames, implicit_renames))?;
                        }
                    }
                }
            }
        }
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
            let mut actions = changed_facets(before.as_ref(), after.as_ref());
            match (&before, &after) {
                (None, Some(Value::SectionMeeting(link))) | (Some(Value::SectionMeeting(link)), None)
                    if link.code != link.meeting =>
                {
                    self.manage_join(base, next, &link.meeting, &participants)?
                }
                _ => {}
            }
            if let (Some(Value::SectionMeeting(old)), Some(Value::SectionMeeting(new))) = (&before, &after)
                && old.code == new.code
                && (old.meeting != new.meeting || old.contained != new.contained)
            {
                for link in [old, new] {
                    if link.code != link.meeting {
                        self.manage_join(base, next, &link.meeting, &participants)?;
                    }
                }
                let mut expected = old.clone();
                expected.meeting.clone_from(&new.meeting);
                expected.contained = new.contained;
                expected.reason.clone_from(&new.reason);
                if expected == *new
                    && old.attending_faculty.is_none()
                    && old.counts_toward_contact.unwrap_or(true)
                    && old.participates_in_curriculum.unwrap_or(true)
                    && old.participates_in_matching.unwrap_or(true)
                    && old.within_section.unwrap_or(true)
                    && base.contains_key(format!("meeting/{}", old.code).as_bytes())
                    && next.contains_key(format!("meeting/{}", old.code).as_bytes())
                {
                    continue;
                }
            }
            if let (Some(Value::Meeting(old)), Some(Value::Meeting(new))) = (&before, &after)
                && old.code == new.code
                && (old.join_id.is_some() != participants.contains_key(&new.code)
                    || old.cross_listed != new.cross_listed)
                && (old.join_id.is_some() || participants.contains_key(&new.code))
            {
                let mut expected = old.clone();
                expected.cross_listed = new.cross_listed;
                if old.join_id.is_some() != participants.contains_key(&new.code) {
                    expected.manager.clone_from(&new.manager);
                }
                self.manage_join(base, next, &new.code, &participants)?;
                if expected == *new {
                    continue;
                }
            }
            if let Some(Value::Section(section)) = after.as_ref() {
                let old = match before.as_ref() {
                    Some(Value::Section(value)) => Some(value),
                    _ => None,
                };
                actions.retain(|a| *a != Action::EditAllocation);
                if self.teaching_changes(base, next, old, section, renames)? {
                    actions.retain(|a| *a != Action::SectionRoster);
                }
            }
            if actions.is_empty() {
                continue;
            }
            if !self.college_admin
                && actions.iter().any(|a| {
                    matches!(a, Action::CurriculumRule | Action::ConflictPriority | Action::ProgramRequirements)
                })
            {
                for (records, rule) in [(base, before.as_ref()), (next, after.as_ref())] {
                    if let Some(rule) = rule
                        && hard_curriculum_rule(records, rule)?
                    {
                        return Err(CommitError::Forbidden);
                    }
                }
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
            if !self.college_admin && override_changed(before.as_ref(), after.as_ref()) {
                for (records, value, current) in [(base, before.as_ref(), false), (next, after_final.as_ref(), true)] {
                    if let Some(value) = value {
                        for (action, key) in override_actions(value, records)? {
                            let resource = self.target(records, key)?;
                            let resource =
                                if current { prior_resource(resource, renames, implicit_renames) } else { resource };
                            self.check(action, &resource)?;
                        }
                    }
                }
            }
            for action in actions {
                if action == Action::HandoffMeeting {
                    let (Some(old), Some(new)) = (&source, &destination) else { return Err(CommitError::Forbidden) };
                    // Establishing an explicit manager during formation and clearing
                    // it on dissolution are distinct from transferring a surviving join.
                    let Some(Value::Meeting(candidate)) = &after_final else { return Err(CommitError::Forbidden) };
                    if matches!(&before,Some(Value::Meeting(m)) if m.join_id.is_some())
                        && participants.contains_key(&candidate.code)
                        && old.manager.as_ref().or(old.department.as_ref())
                            != new.manager.as_ref().or(new.department.as_ref())
                    {
                        let to = new.manager.as_deref().or(new.department.as_deref()).ok_or(CommitError::Forbidden)?;
                        if !self
                            .book
                            .handoff(self.actor, self.college_admin, &old.key, to, self.limits)
                            .map_err(invalid)?
                        {
                            return Err(CommitError::ActionDenied { action, resource: old.key.clone() });
                        }
                    } else {
                        self.check(action, old)?;
                    }
                    continue;
                }
                if let Some(resource) = &source {
                    personal |= self.check_facet(base, action, resource)?;
                }
                if let Some(resource) = &destination
                    && source.as_ref().is_none_or(|old| old.department != resource.department)
                {
                    personal |= self.check_facet(base, action, resource)?;
                }
                if let Some(Value::Meeting(s)) = &after_final
                    && let Some(linked) = participants.get(&s.code)
                    && matches!(action, Action::SectionDelivery | Action::SectionRoster | Action::SectionListings)
                {
                    for member in linked {
                        let target = self.target(next, format!("section_meeting/{member}"))?;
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
                            let meeting = after_final.as_ref().ok_or_else(|| invalid("missing meeting"))?;
                            let owner = self.resource(next, meeting)?;
                            self.check_room(next, &room, &owner, &target)?;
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
            for change in changes.iter().filter(|change| change.before != change.after) {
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
                if !key.starts_with(b"meeting/") && !key.starts_with(b"section_meeting/") {
                    continue;
                }
                let value = decode(bytes)?;
                if matches!(&value, Value::Meeting(section) if section.slot_tags.contains(name))
                    || matches!(&value, Value::SectionMeeting(member) if member.slot_tags.contains(name))
                {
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
        if self.college_admin && !matches!(value, Value::Meeting(_)) {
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
            if let (Some(old), Some(new)) = (old.strip_prefix("meeting/"), new.strip_prefix("meeting/")) {
                old_to_new.insert(old, new);
            }
        }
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
                let target = self.target(base, format!("assignment/{source}"))?;
                if personal {
                    self.check_placement(&target)?;
                } else {
                    self.check(Action::Placement, self.book.committed_placement(&target))?;
                }
            }
            if let Some(after) = after {
                let target = prior_resource(self.target(records, format!("assignment/{code}"))?, policy_renames, &[]);
                if personal {
                    self.check_placement(&target)?;
                } else {
                    self.check(Action::Placement, self.book.committed_placement(&target))?;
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
    for department in resource.department.iter_mut().chain(resource.manager.iter_mut()) {
        if let Some((old, _)) = explicit.iter().find(|(_, new)| new.strip_prefix("department/") == Some(department))
            && let Some(old) = old.strip_prefix("department/")
        {
            *department = old.to_owned();
        }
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

// Check the actual transformation on both sides. A client cannot authorize
// extra fields by identifying a change as a preset.
fn override_actions(value: &Value, records: &Records) -> Result<Vec<(Action, String)>, CommitError> {
    let mut checks = Vec::new();
    match value {
        Value::SectionMeeting(link) => {
            let shared = link.code != link.meeting;
            let exceptional = link.counts_toward_contact == Some(false)
                || link.within_section == Some(false)
                || link.participates_in_curriculum == Some(false)
                || link.participates_in_matching == Some(false)
                || link.attending_faculty.is_some();
            if !shared && !exceptional && link.reason.is_empty() {
                return Ok(checks);
            }
            let ordinary_students = link.within_section.unwrap_or(true)
                && link.participates_in_curriculum.unwrap_or(true)
                && link.participates_in_matching.unwrap_or(true);
            if !ordinary_students || link.reason.trim().is_empty() {
                return Err(CommitError::Forbidden);
            }
            let action = if !shared
                && link.counts_toward_contact == Some(false)
                && link.attending_faculty.as_ref().is_some_and(|a| a.names.is_empty())
            {
                let Some(bytes) = records.get(format!("meeting/{}", link.meeting).as_bytes()) else {
                    return Err(CommitError::Forbidden);
                };
                if !matches!(decode(bytes)?,Value::Meeting(m) if m.schedule_type.as_deref()==Some("si") && m.contact_hours==Some(1.0) && m.additional_faculty.is_empty())
                {
                    return Err(CommitError::Forbidden);
                }
                Action::SupplementalInstruction
            } else if link.counts_toward_contact.unwrap_or(true)
                && (shared || shared_participants(records)?.contains_key(&link.meeting))
            {
                // Delegated sharing can confirm the assigned roster but cannot drop staff.
                if let Some(attendees) = &link.attending_faculty {
                    let (owner, _) = split_key(&link.code)?;
                    let Some(bytes) = records.get(format!("section/{owner}").as_bytes()) else {
                        return Err(CommitError::Forbidden);
                    };
                    if !matches!(decode(bytes)?, Value::Section(s) if s.faculty==attendees.names) {
                        return Err(CommitError::Forbidden);
                    }
                }
                Action::SharedMeeting
            } else {
                return Err(CommitError::Forbidden);
            };
            checks.push((action, format!("section_meeting/{}", link.code)));
            checks.push((action, format!("meeting/{}", link.meeting)));
        }
        Value::Meeting(m) => {
            if m.display_only || !m.additional_faculty.is_empty() || !m.reason.is_empty() {
                return Err(CommitError::Forbidden);
            }
            if m.overlaps.is_empty() && m.effects.is_empty() && m.room_exceptions.is_empty() {
                return Ok(checks);
            }
            let (action, other) = match m.room_exceptions.as_slice() {
                [] if m.overlaps.len() == 1 => (Action::ConcurrentTeaching, &m.overlaps[0].other),
                [room] if room.contained => (Action::ContainedMeeting, &room.other),
                _ => return Err(CommitError::Forbidden),
            };
            if m.effects.len() != m.overlaps.len()
                || m.effects.iter().zip(&m.overlaps).any(|(e, pair)| {
                    e.skip_windows
                        || e.skip_occupancy
                        || !e.skip_preferences
                        || e.faculty != pair.faculty
                        || &pair.other != other
                })
            {
                return Err(CommitError::Forbidden);
            }
            checks.push((action, format!("meeting/{}", m.code)));
            checks.push((action, format!("meeting/{other}")));
        }
        _ => {}
    }
    Ok(checks)
}

fn override_changed(before: Option<&Value>, after: Option<&Value>) -> bool {
    match (before, after) {
        (Some(Value::Meeting(a)), Some(Value::Meeting(b))) => {
            (a.display_only, &a.effects, &a.additional_faculty, &a.overlaps, &a.room_exceptions, &a.reason)
                != (b.display_only, &b.effects, &b.additional_faculty, &b.overlaps, &b.room_exceptions, &b.reason)
        }
        (Some(Value::SectionMeeting(a)), Some(Value::SectionMeeting(b))) => {
            (
                &a.meeting,
                &a.attending_faculty,
                a.counts_toward_contact,
                a.within_section,
                a.participates_in_curriculum,
                a.participates_in_matching,
                &a.reason,
            ) != (
                &b.meeting,
                &b.attending_faculty,
                b.counts_toward_contact,
                b.within_section,
                b.participates_in_curriculum,
                b.participates_in_matching,
                &b.reason,
            )
        }
        (Some(Value::SectionMeeting(_)), _)
        | (_, Some(Value::SectionMeeting(_)))
        | (Some(Value::Meeting(_)), _)
        | (_, Some(Value::Meeting(_))) => true,
        _ => false,
    }
}

// Editing an included set can change a hard rule just as directly as editing its root.
fn hard_curriculum_rule(records: &Records, rule: &Value) -> Result<bool, CommitError> {
    let group = match rule {
        Value::AntiConflict(rule) => return Ok(rule.priority == 0),
        Value::ConflictGroup(group) => group,
        _ => return Ok(false),
    };
    let prefix = format!("conflict_group/{}\0{}\0", group.department, group.program);
    let mut pending = Vec::new();
    for (key, bytes) in records.range(prefix.as_bytes().to_vec()..) {
        if !key.starts_with(prefix.as_bytes()) {
            break;
        }
        if let Value::ConflictGroup(root) = decode(bytes)?
            && root.priority == 0
            && root.reduction.is_none()
        {
            pending.push(root.name);
        }
    }
    let mut seen = BTreeSet::new();
    while let Some(name) = pending.pop() {
        if name == group.name {
            return Ok(true);
        }
        if seen.insert(name.clone())
            && let Some(bytes) = records.get(format!("{prefix}{name}").as_bytes())
            && let Value::ConflictGroup(member) = decode(bytes)?
        {
            pending.extend(member.includes);
        }
    }
    Ok(false)
}

fn specified_rooms(records: &Records, value: Option<&Value>) -> Result<BTreeSet<String>, CommitError> {
    let (names, tags) = match value {
        Some(Value::Meeting(m)) => (&m.rooms, &m.room_tags),
        Some(Value::SectionMeeting(m)) => (&m.rooms, &m.room_tags),
        _ => return Ok(BTreeSet::new()),
    };
    let mut rooms: BTreeSet<_> = names.iter().cloned().collect();
    for tag in tags {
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
    let mut targets = Vec::new();
    match value {
        Some(Value::SectionMeeting(link)) => targets.push(format!("meeting/{}", link.meeting)),
        Some(Value::Meeting(m)) => {
            targets.extend(m.overlaps.iter().map(|e| format!("meeting/{}", e.other)));
            targets.extend(m.room_exceptions.iter().map(|e| format!("meeting/{}", e.other)));
        }
        _ => {}
    }
    for key in targets {
        let resource = authority.target(records, key)?;
        authority.check(Action::SectionListings, &prior_resource(resource, explicit, implicit))?;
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
        if rooms.is_empty() && previous.is_none_or(|(_, old)| old.is_empty()) {
            continue;
        }
        let owner = authority.target(records, format!("meeting/{}", section.name))?;
        let destination = prior_resource(owner.clone(), renames, &[]);
        let mut retained = None;
        // Separating an existing member restores its authored options. Check
        // the rooms against the returning department. Explicit option edits
        // still require the committed manager's permission.
        if previous.is_none()
            && let Some(bytes) = base.get(format!("section_meeting/{}", section.name).as_bytes())
            && let Value::SectionMeeting(old_member) = decode(bytes)?
            && old_member.code != old_member.meeting
            && base.contains_key(format!("meeting/{}", section.name).as_bytes())
        {
            for room in &rooms {
                let target = authority.target(records, format!("room/{room}"))?;
                authority.check_room(records, room, &owner, &prior_resource(target, renames, &[]))?;
            }
            continue;
        }
        if let Some((source, previous_rooms)) = previous {
            let original = authority.target(base, format!("meeting/{source}"))?;
            let transferred = original.manager.as_ref().or(original.department.as_ref())
                != destination.manager.as_ref().or(destination.department.as_ref());
            if transferred && previous_rooms == &rooms && original.manager != destination.manager {
                for room in &rooms {
                    let target = authority.target(records, format!("room/{room}"))?;
                    authority.check_room(records, room, &owner, &prior_resource(target, renames, &[]))?;
                }
                continue;
            }
            if !transferred && previous_rooms == &rooms {
                continue;
            }
            authority.check(Action::SectionRoomOptions, &original)?;
            if !transferred {
                retained = Some(previous_rooms);
            }
        }
        if retained.is_none() {
            authority.check(Action::SectionRoomOptions, &destination)?;
        }
        for room in rooms {
            if retained.is_some_and(|old| old.contains(room)) {
                continue;
            }
            let target = authority.target(records, format!("room/{room}"))?;
            authority.check_room(records, room, &owner, &prior_resource(target, renames, &[]))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Action, CommitError, Records, Value, override_actions, protect_score};
    use super::{Change, CommitAuthority};
    use crate::authorization::{Grant, GrantBook, GrantScope};
    use crate::transactions::canonical;
    use crate::wire::{
        Course, Department, Faculty, FacultyEffect, FacultyOverlap, Meeting, Record, RoomException, Section,
        TeachingAllocation,
    };

    #[test]
    fn cross_department_roster_and_allocations_are_independent() {
        let grants: Vec<_> = [
            ("Joe", "CS", Action::SectionRoster),
            ("Joe", "CS", Action::EditAllocation),
            ("Deputy", "CS", Action::RemoveInstructor),
            ("Vinodh", "Math", Action::RemoveInstructor),
            ("Vinodh", "Math", Action::EditAllocation),
        ]
        .into_iter()
        .map(|(actor, department, action)| Grant {
            name: format!("{actor}-{}", action.name()),
            grantee: actor.into(),
            issuer: "Dean".into(),
            parent: None,
            action,
            scope: GrantScope::Department(department.into()),
            delegable: false,
        })
        .collect();
        let empty = Section { code: "CS 2100-01".into(), course: "CS 2100".into(), ..Default::default() };
        let assigned = Section { faculty: vec!["Kevin".into()], ..empty.clone() };
        let allocated = Section {
            allocations: vec![TeachingAllocation { faculty: "Kevin".into(), credits: 2.0 }],
            ..assigned.clone()
        };
        let record = |value| canonical(Record { value: Some(value) }).unwrap();
        let faculty =
            record(Value::Faculty(Faculty { name: "Kevin".into(), department: "Math".into(), ..Default::default() }));
        let course =
            record(Value::Course(Course { code: "CS 2100".into(), department: "CS".into(), ..Default::default() }));
        let allows_with_closure = |actor: &str, old: &Section, new: &Section, closed: &[&str]| {
            let (key, before) = record(Value::Section(old.clone()));
            let (_, after) = record(Value::Section(new.clone()));
            let mut base = Records::from([course.clone(), faculty.clone(), (key.clone(), before.clone())]);
            base.extend(["CS", "Math"].map(|name| record(Value::Department(Department { name: name.into() }))));
            let next = Records::from([course.clone(), faculty.clone(), (key.clone(), after.clone())]);
            let change = Change { key, before: Some(before), after: Some(after) };
            let book = GrantBook::new(
                "Fall".into(),
                ["Dean".into()].into(),
                grants.clone(),
                vec![],
                closed.iter().map(|name| (*name).into()).collect(),
                false,
            )
            .unwrap()
            .prepare_records(&base)
            .unwrap();
            let auth = CommitAuthority { actor, book: &book, term: "Fall", college_admin: false, limits: None };
            match auth.explicit(&base, &next, &[change], &[], &[]) {
                Ok(false) => true,
                Err(CommitError::ActionDenied { .. }) => false,
                other => panic!("unexpected decision {other:?}"),
            }
        };
        let allows = |actor: &str, old: &Section, new: &Section| allows_with_closure(actor, old, new, &[]);
        assert!(allows_with_closure("Deputy", &allocated, &empty, &["Math"]));
        assert!(!allows_with_closure("Deputy", &allocated, &empty, &["CS"]));
        assert!(allows_with_closure("Vinodh", &allocated, &empty, &["CS"]));
        assert!(!allows_with_closure("Vinodh", &allocated, &empty, &["Math"]));
        assert!(allows_with_closure("Joe", &allocated, &empty, &["Math"]));
        assert!(!allows_with_closure("Vinodh", &assigned, &allocated, &["Math"]));
        assert!(allows("Joe", &empty, &assigned));
        assert!(!allows("Vinodh", &empty, &assigned));
        assert!(allows("Joe", &allocated, &empty));
        assert!(allows("Vinodh", &allocated, &empty));
        assert!(allows("Deputy", &allocated, &empty));
        assert!(allows("Vinodh", &assigned, &allocated));
        assert!(!allows("Joe", &assigned, &allocated));
        assert!(!allows("Joe", &allocated, &assigned));
        assert!(!allows("Joe", &empty, &allocated));
    }
    #[test]
    fn delegated_pair_requires_exact_effects_on_both_endpoints() {
        let records = Records::new();
        let mut m = Meeting {
            code: "A.1".into(),
            overlaps: vec![FacultyOverlap { faculty: "Ada".into(), other: "B.1".into(), reason: "approved".into() }],
            effects: vec![FacultyEffect { faculty: "Ada".into(), skip_preferences: true, ..Default::default() }],
            ..Default::default()
        };
        let actions = |m: &Meeting| override_actions(&Value::Meeting(m.clone()), &records);
        assert_eq!(
            actions(&m).unwrap(),
            [(Action::ConcurrentTeaching, "meeting/A.1".into()), (Action::ConcurrentTeaching, "meeting/B.1".into())]
        );
        m.effects[0].skip_windows = true;
        assert!(actions(&m).is_err());
        m.effects[0].skip_windows = false;
        m.room_exceptions.push(RoomException {
            room: "Lab".into(),
            other: "B.1".into(),
            reason: "approved".into(),
            contained: false,
        });
        assert!(actions(&m).is_err());
        m.room_exceptions[0].contained = true;
        assert!(actions(&m).unwrap().iter().all(|(action, _)| *action == Action::ContainedMeeting));
        m.display_only = true;
        assert!(actions(&m).is_err());
    }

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
