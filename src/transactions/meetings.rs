//! Resolve listing references once, before domain expansion and curriculum scoring.
use super::{CommitError, invalid, is_activity, ordered_pair, section_block};
use crate::wire::Section;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn physical_key(name: &str) -> &str {
    name.strip_suffix(".1").unwrap_or(name)
}

pub(super) fn resolve_attendance(
    sections: &mut BTreeMap<&str, Section>,
    faculty: &BTreeSet<&str>,
) -> Result<(), CommitError> {
    let mut resolved = Vec::new();
    for (&code, s) in sections.iter() {
        let suffix =
            code.rsplit_once('.').filter(|(_, tail)| !tail.is_empty() && tail.bytes().all(|c| c.is_ascii_digit()));
        if let Some(parent) = &s.meeting_of {
            let Some((base, number)) = suffix else {
                return Err(invalid(format!("missing meeting number for {code}")));
            };
            let owner = sections.get(parent.as_str()).ok_or_else(|| invalid(format!("missing listing {parent}")))?;
            if base != parent
                || number.starts_with('0')
                || number.parse::<u32>().unwrap_or(0) < 2
                || owner.meeting_of.is_some()
                || owner.primary_section.is_some()
                || owner.unscheduled
                || owner.course != s.course
                || owner.department != s.department
                || s.unscheduled
                || s.primary_section.is_some()
                || !s.faculty.is_empty()
                || s.workload_credits.is_some()
                || s.credit_hours.is_some()
                || s.seats_capacity.is_some()
                || s.waitlist_capacity.is_some()
                || s.campus.is_some()
                || s.delivery_method.is_some()
                || s.enrollment_classification.is_some()
            {
                return Err(invalid(format!("invalid additional meeting {code}")));
            }
        } else if suffix.is_some() {
            return Err(invalid(format!("reserved meeting suffix on {code}")));
        }
        if s.faculty.iter().any(|name| !faculty.contains(name.as_str())) {
            return Err(invalid(format!("unknown faculty assigned to {code}")));
        }
        if (s.primary_section.is_some() || s.shared_from.is_some())
            && (s.attending_faculty.is_some()
                || !s.rooms.is_empty()
                || !s.slots.is_empty()
                || !s.room_tags.is_empty()
                || !s.slot_tags.is_empty()
                || s.requires_room
                || !s.overlaps.is_empty())
        {
            return Err(invalid(format!("linked meeting {code} cannot own physical details")));
        }
        if let Some(primary) = &s.primary_section {
            let owner =
                sections.get(primary.as_str()).ok_or_else(|| invalid(format!("unknown primary section {primary}")))?;
            if primary == code
                || owner.primary_section.is_some()
                || owner.meeting_of.is_some()
                || section_block(s) != section_block(owner)
                || s.shared_from.is_some()
                || !s.faculty.is_empty()
                || s.counts_toward_contact.is_some()
                || s.participates_in_curriculum.is_some()
            {
                return Err(invalid(format!("invalid cross-listing {code}")));
            }
        }
        let roster = &sections[s.meeting_of.as_deref().unwrap_or(code)].faculty;
        if let Some(shared) = &s.shared_from {
            let other =
                sections.get(shared.as_str()).ok_or_else(|| invalid(format!("missing shared meeting {shared}")))?;
            if s.unscheduled
                || !is_activity(other)
                || section_block(s) != section_block(other)
                || (other.attending_faculty.is_none()
                    && roster
                        != &sections
                            .get(other.meeting_of.as_deref().unwrap_or(shared))
                            .ok_or_else(|| invalid("missing shared listing"))?
                            .faculty)
            {
                return Err(invalid(format!(
                    "invalid shared meeting {code}, check block, owner and explicit attendance"
                )));
            }
        }
        if is_activity(s) && (s.meeting_of.is_some() || s.attending_faculty.is_some()) {
            resolved.push((code, s.attending_faculty.as_ref().map_or(roster, |a| &a.names).clone()));
        }
    }
    for (code, names) in resolved {
        sections.get_mut(code).unwrap().faculty = names;
    }
    let mut exceptions = BTreeSet::new();
    for (&code, s) in sections.iter() {
        for e in &s.overlaps {
            if !is_activity(s)
                || e.other == code
                || e.reason.trim().is_empty()
                || !s.faculty.contains(&e.faculty)
                || !sections.get(e.other.as_str()).is_some_and(|o| is_activity(o) && o.faculty.contains(&e.faculty))
                || !exceptions.insert((&e.faculty, ordered_pair(code, &e.other)))
            {
                return Err(invalid(format!("invalid faculty overlap exception on {code} with {}", e.other)));
            }
        }
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Meetings<'a> {
    // Each physical activity owns one placement. Selectors retain the distinction
    // between a whole listing and its explicit first meeting.
    pub all: BTreeMap<&'a str, Vec<&'a str>>,
    pub curriculum: BTreeMap<&'a str, Vec<&'a str>>,
    pub listings: BTreeMap<&'a str, Vec<&'a str>>,
    individual: BTreeMap<&'a str, &'a str>,
}

impl<'a> Meetings<'a> {
    pub fn new(sections: &'a BTreeMap<&str, Section>) -> Result<Self, CommitError> {
        let mut result = Self::default();
        for s in sections.values().filter(|s| s.primary_section.is_none()) {
            let listing = s.meeting_of.as_deref().unwrap_or(&s.code);
            let all = result.all.entry(listing).or_default();
            let curriculum = result.curriculum.entry(listing).or_default();
            if s.unscheduled {
                continue;
            }
            let owner = s.shared_from.as_deref().unwrap_or(&s.code);
            if all.contains(&owner) {
                return Err(invalid(format!("duplicate meeting {owner} for {listing}")));
            }
            all.push(owner);
            if s.participates_in_curriculum.unwrap_or(true) {
                curriculum.push(owner);
            }
            result.individual.insert(&s.code, owner);
        }
        for group in result.all.values_mut().chain(result.curriculum.values_mut()) {
            group.sort_unstable();
        }
        for s in sections.values().filter(|s| s.meeting_of.is_none()) {
            let code = s.code.as_str();
            if let Some(primary) = s.primary_section.as_deref() {
                result.all.insert(code, result.all[primary].clone());
                if let Some(&owner) = result.individual.get(primary) {
                    result.individual.insert(code, owner);
                }
            }
            for &owner in &result.all[code] {
                result.listings.entry(owner).or_default().push(code);
            }
        }
        Ok(result)
    }

    pub fn select(&self, selector: &str) -> Result<Vec<&'a str>, CommitError> {
        if let Some(all) = self.all.get(selector) {
            return Ok(all.clone());
        }
        let key = physical_key(selector);
        if let Some(&owner) = self.individual.get(key)
            && (key == selector || self.all.contains_key(key))
        {
            return Ok(vec![owner]);
        }
        Err(invalid(format!("unknown meeting selector {selector}")))
    }

    pub fn single(&self, selector: &str) -> Result<Option<&'a str>, CommitError> {
        let meetings = self.select(selector)?;
        if meetings.len() > 1 {
            return Err(invalid(format!("select a numbered meeting for {selector}")));
        }
        Ok(meetings.first().copied())
    }
}
