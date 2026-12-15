//! Resolve listing references once, before domain expansion and curriculum scoring.
use super::{CommitError, invalid, ordered_pair, section_block};
use crate::input::SectionBlock;
use crate::wire::{Meeting, PreparedMeeting, RoomShare, Section, SectionMeeting, Slot, record::Value};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn split_key(key: &str) -> Result<(&str, u32), CommitError> {
    if let Some((owner, suffix)) = key.rsplit_once('.')
        && !owner.trim().is_empty()
        && !owner.contains('\0')
        && !suffix.starts_with('0')
        && suffix.bytes().all(|c| c.is_ascii_digit())
        && let Ok(number) = suffix.parse::<u32>()
    {
        return Ok((owner, number));
    }
    Err(invalid(format!("invalid meeting key {key}")))
}

#[derive(Default)]
pub(super) struct Meetings<'a> {
    pub raw: BTreeMap<&'a str, &'a Meeting>,
    pub domains: BTreeMap<&'a str, PreparedMeeting>,
    pub all: BTreeMap<&'a str, Vec<&'a str>>,
    pub within: BTreeMap<&'a str, Vec<&'a str>>,
    pub curriculum: BTreeMap<&'a str, Vec<&'a str>>,
    matching: BTreeMap<&'a str, Vec<&'a str>>,
    individual: BTreeMap<(&'a str, u32), &'a SectionMeeting>,
    aliases: BTreeMap<&'a str, &'a str>,
}

impl<'a> Meetings<'a> {
    pub fn new(
        values: &'a [Value],
        sections: &'a BTreeMap<&str, Section>,
        faculty: &BTreeSet<&str>,
    ) -> Result<Self, CommitError> {
        let mut out = Self::default();
        for s in sections.values() {
            let code = s.code.as_str();
            if code.rsplit_once('.').is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                || s.faculty.iter().any(|f| !faculty.contains(f.as_str()))
            {
                return Err(invalid(format!("invalid listing or roster {code}")));
            }
            if let Some(primary) = &s.primary_section {
                let owner =
                    sections.get(primary.as_str()).ok_or_else(|| invalid(format!("unknown primary {primary}")))?;
                if owner.primary_section.is_some() || section_block(owner) != section_block(s) || !s.faculty.is_empty()
                {
                    return Err(invalid(format!("invalid alias {code}")));
                }
                out.aliases.insert(code, primary);
            }
            out.all.insert(code, Vec::new());
            out.curriculum.insert(code, Vec::new());
            out.matching.insert(code, Vec::new());
        }
        for value in values {
            if let Value::Meeting(m) = value {
                let (owner, _) = split_key(&m.code)?;
                let listing = sections.get(owner).ok_or_else(|| invalid(format!("missing owner {owner}")))?;
                if m.reason.trim().is_empty()
                    && (m.display_only
                        || !m.additional_faculty.is_empty()
                        || m.effects.iter().any(|e| {
                            e.skip_windows || e.skip_occupancy || !m.overlaps.iter().any(|p| p.faculty == e.faculty)
                        }))
                {
                    return Err(invalid(format!("missing exception reason on {}", m.code)));
                }
                if m.display_only && !m.requires_room {
                    return Err(invalid("reported location needs a room"));
                }
                out.raw.insert(&m.code, m);
                out.domains.insert(
                    &m.code,
                    PreparedMeeting {
                        code: m.code.clone(),
                        owner: owner.into(),
                        department: listing.department.clone(),
                        rooms: m.rooms.clone(),
                        slots: m.slots.clone(),
                        requires_room: m.requires_room,
                        reserves_room: (m.requires_room || !m.rooms.is_empty() || !m.room_tags.is_empty())
                            && !m.display_only,
                        credit_hours: listing.credit_hours,
                        faculty: m.additional_faculty.clone(),
                        ..Default::default()
                    },
                );
            }
        }
        for value in values {
            let Value::SectionMeeting(link) = value else { continue };
            let (listing, n) = split_key(&link.code)?;
            let s = sections.get(listing).ok_or_else(|| invalid(format!("unknown listing {listing}")))?;
            let key = link.meeting.as_str();
            let domain = out.domains.get_mut(key).ok_or_else(|| invalid(format!("missing physical meeting {key}")))?;
            if link.reason.trim().is_empty()
                && (link.code != link.meeting
                    || link.attending_faculty.is_some()
                    || [
                        link.within_section,
                        link.participates_in_curriculum,
                        link.participates_in_matching,
                        link.counts_toward_contact,
                    ]
                    .contains(&Some(false)))
            {
                return Err(invalid(format!("missing participation reason on {}", link.code)));
            }
            if s.unscheduled
                || s.primary_section.is_some()
                || section_block(s) != SectionBlock::from_code(&domain.owner)
                || out.all[listing].contains(&key)
            {
                return Err(invalid(format!("invalid membership {}", link.code)));
            }
            out.individual.insert((listing, n), link);
            out.all.get_mut(listing).unwrap().push(key);
            if link.within_section.unwrap_or(true) {
                out.within.entry(listing).or_default().push(key);
            }
            if link.participates_in_curriculum.unwrap_or(true) {
                out.curriculum.get_mut(listing).unwrap().push(key);
            }
            if link.participates_in_matching.unwrap_or(true) {
                out.matching.get_mut(listing).unwrap().push(key);
            }
            domain.faculty.extend(link.attending_faculty.as_ref().map_or(&s.faculty, |r| &r.names).iter().cloned());
            domain.listings.push(listing.into());
        }
        for (&key, m) in &out.raw {
            let owner = out
                .individual
                .get(&split_key(key)?)
                .filter(|l| l.meeting == key)
                .ok_or_else(|| invalid(format!("missing owning membership {key}")))?;
            let d = out.domains.get_mut(key).unwrap();
            let roster = &sections[d.owner.as_str()].faculty;
            if d.listings.iter().any(|listing| sections[listing.as_str()].faculty != *roster)
                && out.individual.values().any(|l| l.meeting == owner.meeting && l.attending_faculty.is_none())
            {
                return Err(invalid(format!("review shared attendance for {key}")));
            }
            d.faculty.sort();
            d.faculty.dedup();
            if d.faculty.iter().any(|name| !faculty.contains(name.as_str()))
                || m.effects.iter().any(|e| !d.faculty.contains(&e.faculty))
                || m.effects.windows(2).any(|w| w[0].faculty == w[1].faculty)
            {
                return Err(invalid(format!("invalid attendance or faculty effects on {key}")));
            }
            d.preference_faculty = d
                .faculty
                .iter()
                .filter(|f| !m.effects.iter().any(|e| &e.faculty == *f && e.skip_preferences))
                .cloned()
                .collect();
        }
        for s in sections.values() {
            let code = s.code.as_str();
            if let Some(primary) = s.primary_section.as_deref() {
                let keys = out.all[primary].clone();
                for key in &keys {
                    out.domains.get_mut(key).unwrap().listings.push(code.into());
                }
                out.all.insert(code, keys);
                out.matching.insert(code, out.matching[primary].clone());
            } else if !s.unscheduled && out.all[code].is_empty() {
                return Err(invalid(format!("missing meetings for {code}")));
            }
        }
        for group in out.all.values_mut().chain(out.curriculum.values_mut()).chain(out.matching.values_mut()) {
            group.sort_unstable();
        }
        let mut exceptions = BTreeSet::new();
        let mut shares = BTreeSet::new();
        for (&key, m) in &out.raw {
            for e in &m.overlaps {
                if e.other == key
                    || e.reason.trim().is_empty()
                    || !out.domains[key].faculty.contains(&e.faculty)
                    || !out.domains.get(e.other.as_str()).is_some_and(|d| d.faculty.contains(&e.faculty))
                    || (out.domains[key].preference_faculty.contains(&e.faculty)
                        && out.domains[e.other.as_str()].preference_faculty.contains(&e.faculty))
                    || !exceptions.insert((&e.faculty, ordered_pair(key, &e.other)))
                {
                    return Err(invalid(format!("invalid faculty overlap on {key}")));
                }
            }
            for e in &m.room_exceptions {
                let other = e.other.as_str();
                if other == key
                    || e.reason.trim().is_empty()
                    || !out.domains[key].reserves_room
                    || !out.domains.get(other).is_some_and(|d| d.reserves_room)
                    || !shares.insert((&e.room, ordered_pair(key, other)))
                {
                    return Err(invalid(format!("invalid room exception on {key}")));
                }
                for (a, b) in [(key, other), (other, key)] {
                    out.domains
                        .get_mut(a)
                        .unwrap()
                        .room_shares
                        .push(RoomShare { room: e.room.clone(), other: b.into() });
                }
            }
        }
        for d in out.domains.values_mut() {
            d.listings.sort();
            d.room_shares.sort_by(|a, b| (&a.room, &a.other).cmp(&(&b.room, &b.other)));
        }
        Ok(out)
    }

    pub fn validate_containment(&self, slots: &BTreeMap<&str, &Slot>) -> Result<(), CommitError> {
        for (&key, short) in &self.raw {
            for exception in short.room_exceptions.iter().filter(|e| e.contained) {
                let other = exception.other.as_str();
                let long = self.raw[other];
                let fixed = |m: &Meeting| {
                    if m.rooms.as_slice() != [exception.room.as_str()]
                        || !m.room_tags.is_empty()
                        || !m.slot_tags.is_empty()
                        || m.slots.len() != 1
                    {
                        return None;
                    }
                    slots.get(m.slots[0].as_str()).copied()
                };
                let valid = fixed(short).zip(fixed(long)).is_some_and(|(a, b)| {
                    a.start == b.start
                        && a.duration < b.duration
                        && a.days & !b.days == 0
                        && (self.block(key) == self.block(other) || self.block(other) == SectionBlock::Full)
                });
                let a = &self.domains[key];
                let b = &self.domains[other];
                let covered = a.faculty.iter().filter(|name| b.faculty.contains(name)).all(|name| {
                    short.overlaps.iter().any(|e| e.other == other && e.faculty == *name)
                        && !a.preference_faculty.contains(name)
                        && b.preference_faculty.contains(name)
                        && !long.effects.iter().chain(&short.effects).any(|e| e.faculty == *name && e.skip_occupancy)
                });
                if !valid || !covered {
                    return Err(invalid(format!("invalid contained meeting {key} in {other}")));
                }
            }
        }
        Ok(())
    }

    pub fn block(&self, key: &str) -> SectionBlock {
        SectionBlock::from_code(&self.domains[key].owner)
    }

    pub fn select(&self, selector: &str) -> Result<Vec<&'a str>, CommitError> {
        self.resolve(selector, false)
    }
    pub fn matching(&self, selector: &str) -> Result<Vec<&'a str>, CommitError> {
        self.resolve(selector, true)
    }
    fn resolve(&self, selector: &str, matching: bool) -> Result<Vec<&'a str>, CommitError> {
        if let Some(keys) = if matching { &self.matching } else { &self.all }.get(selector) {
            return Ok(keys.clone());
        }
        let (base, n) = split_key(selector)?;
        let listing = self.aliases.get(base).copied().unwrap_or(base);
        let link = *self
            .individual
            .get(&(listing, n))
            .ok_or_else(|| invalid(format!("unknown meeting selector {selector}")))?;
        if matching && link.participates_in_matching == Some(false) {
            return Ok(vec![]);
        }
        Ok(vec![&link.meeting])
    }
    pub fn single(&self, selector: &str) -> Result<Option<&'a str>, CommitError> {
        let keys = self.select(selector)?;
        if keys.len() > 1 {
            return Err(invalid(format!("select a numbered meeting for {selector}")));
        }
        Ok(keys.first().copied())
    }
}
