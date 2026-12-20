#![allow(clippy::collapsible_if)]

use super::error::Result;
use super::score::*;
#[cfg(feature = "search")]
use std::collections::BTreeMap;
use std::fmt;
use std::fmt::Write;
use std::ops;

//
//
// Input data
// All basic data that is loaded at the start and then
// never modified while the solver runs.
//
//

#[derive(Clone)]
pub struct Input {
    // the name of the term
    pub term_name: String,

    // core schedule data
    pub rooms: Vec<Room>,
    pub time_slots: Vec<TimeSlot>,
    pub faculty: Vec<Faculty>,
    pub sections: Vec<Meeting>,
    pub section_blocks: Vec<SectionBlock>,
    pub partners: Vec<Option<Partner>>,
    pub criteria: Vec<Criterion>,

    // Run-local restrictions on otherwise eligible room and slot pairs.
    #[cfg(feature = "search")]
    pub(crate) restricted_rooms: BTreeMap<(usize, usize), Option<usize>>,

    // matrix of which time slots overlap which for fast lookup
    pub time_slot_conflicts: Vec<Vec<bool>>,
}

/// Derived from the canonical section code. The masks identify the halves
/// in which a section meets.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum SectionBlock {
    A = 1,
    B = 2,
    Full = 3,
}

impl SectionBlock {
    pub const HALVES: [Self; 2] = [Self::A, Self::B];

    pub fn from_code(code: &str) -> Self {
        let Some((_, identifier)) = code.rsplit_once('-') else { return Self::Full };
        let Some((&suffix, digits)) = identifier.as_bytes().split_last() else { return Self::Full };
        if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
            return Self::Full;
        }
        match suffix {
            b'A' => Self::A,
            b'B' => Self::B,
            _ => Self::Full,
        }
    }

    #[inline]
    pub fn overlaps(self, other: Self) -> bool {
        self as u8 & other as u8 != 0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Partner {
    pub other: usize,
    pub short: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct TimeChoice {
    pub slot: usize,
    pub paired: Option<usize>,
}
impl From<usize> for TimeChoice {
    fn from(slot: usize) -> Self {
        Self { slot, paired: None }
    }
}
impl Input {
    pub fn partner(&self, section: usize) -> Option<Partner> {
        self.partners.get(section).copied().flatten()
    }
    pub fn is_contained(&self, section: usize) -> bool {
        self.partner(section).is_some_and(|p| p.short)
    }
    pub fn compatible(&self, short: usize, long: usize) -> bool {
        let (a, b) = (&self.time_slots[short], &self.time_slots[long]);
        a.start_time == b.start_time && a.duration <= b.duration && a.days.days & !b.days.days == 0
    }
    pub fn choices(&self, section: usize) -> impl Iterator<Item = TimeChoice> + '_ {
        let partner = self.partner(section);
        self.sections[section].time_slots.iter().flat_map(move |t| {
            let slot = t.time_slot;
            let count = partner.map_or(1, |p| self.sections[p.other].time_slots.len());
            (0..count).filter_map(move |i| {
                let Some(p) = partner else { return Some(slot.into()) };
                let other = self.sections[p.other].time_slots[i].time_slot;
                let (a, b) = if p.short { (slot, other) } else { (other, slot) };
                self.compatible(a, b).then_some(TimeChoice { slot, paired: Some(other) })
            })
        })
    }
    #[cfg(feature = "search")]
    pub(crate) fn allows_choice(&self, section: usize, choice: TimeChoice, room: Option<usize>) -> bool {
        self.allows_destination(section, choice.slot, room)
            && self.partner(section).is_none_or(|p| self.allows_destination(p.other, choice.paired.unwrap(), room))
    }

    #[cfg(feature = "search")]
    pub(crate) fn allows_destination(&self, section: usize, slot: usize, room: Option<usize>) -> bool {
        room.and_then(|room| self.restricted_rooms.get(&(section, room))).is_none_or(|allowed| *allowed == Some(slot))
    }

    pub(crate) fn derive_section_blocks<'a>(codes: impl IntoIterator<Item = &'a str>) -> Vec<SectionBlock> {
        let blocks: Vec<_> = codes.into_iter().map(SectionBlock::from_code).collect();
        if blocks.iter().all(|&block| block == SectionBlock::Full) { Vec::new() } else { blocks }
    }

    #[inline]
    pub fn block(&self, section: usize) -> SectionBlock {
        if self.section_blocks.is_empty() { SectionBlock::Full } else { self.section_blocks[section] }
    }

    #[inline]
    pub fn room_exclusive(&self, room: usize, a: usize, b: usize) -> bool {
        self.sections[a].reserves_room
            && self.sections[b].reserves_room
            && !self.sections[a].room_shares.contains(&(room, b))
    }

    pub fn meetings_overlap(&self, section: usize, slot: usize, other: usize, other_slot: usize) -> bool {
        self.partner(section).is_none_or(|p| p.other != other)
            && self.time_slot_conflicts[slot][other_slot]
            && (self.section_blocks.is_empty() || self.block(section).overlaps(self.block(other)))
    }

    pub(crate) fn spans_blocks(&self, sections: impl IntoIterator<Item = usize>) -> bool {
        if self.section_blocks.is_empty() {
            return false;
        }
        let mut first = None;
        for section in sections {
            if self.sections[section].time_slots.is_empty() {
                continue;
            }
            let block = self.block(section);
            if let Some(previous) = first {
                if previous != block {
                    return true;
                }
            } else {
                first = Some(block);
            }
        }
        false
    }
}

#[derive(Clone)]
pub struct Room {
    pub name: String,
}

#[derive(Clone)]
pub struct TimeSlot {
    pub name: String,
    pub days: Days,
    pub start_time: Time,
    pub duration: Duration,
}

#[derive(Clone)]
pub struct Faculty {
    pub name: String,
    pub sections: Vec<usize>,
}

#[derive(Clone)]
pub struct Meeting {
    // e.g.,: "CS 1410-02.1"
    pub name: String,

    pub credit_hours: Option<CreditHours>,

    // rooms (if any) and times available for this meeting
    pub rooms: Vec<RoomWithOptionalPriority>,
    pub time_slots: Vec<TimeSlotWithOptionalPriority>,

    // faculty (if any) assigned to this meeting
    pub faculty: Vec<usize>,

    pub reserves_room: bool,
    // Symmetric (room, other meeting) exceptions in this snapshot.
    pub room_shares: Vec<(usize, usize)>,

    // hard conflicts
    pub hard_conflicts: Vec<usize>,

    // scoring criteria that apply to this meeting
    pub criteria: Vec<usize>,

    // any section that might have a scoring interaction with this section
    pub neighbors: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct CreditHours {
    pub value: f64,
}

impl CreditHours {
    pub fn new(value: f64) -> Self {
        CreditHours { value }
    }
}

impl fmt::Display for CreditHours {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.value == 1.0 {
            return write!(f, "1 credit");
        }
        write!(f, "{} credits", self.value)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct RoomWithOptionalPriority {
    pub room: usize,
    pub priority: Option<u8>,
}

#[derive(Clone)]
pub struct TimeSlotWithOptionalPriority {
    pub time_slot: usize,
    pub priority: Option<u8>,
}

#[derive(Clone)]
pub struct RoomWithPriority {
    pub room: usize,
    pub priority: u8,
}

#[derive(Clone)]
pub struct TimeSlotWithPriority {
    pub time_slot: usize,
    pub priority: u8,
}

#[derive(Clone)]
pub struct SectionWithPriority {
    pub section: usize,
    pub priority: u8,
}

#[derive(Clone, Copy, Ord, PartialOrd, PartialEq, Eq)]
pub struct Time {
    pub minutes: u16,
}

impl Time {
    pub fn new(minutes: u16) -> Self {
        Time { minutes }
    }
}

impl ops::Add<Duration> for Time {
    type Output = Self;

    fn add(self, rhs: Duration) -> Self {
        Time { minutes: self.minutes + rhs.minutes }
    }
}

impl ops::Sub for Time {
    type Output = Duration;

    fn sub(self, rhs: Self) -> Duration {
        assert!(self.minutes >= rhs.minutes);
        Duration { minutes: self.minutes - rhs.minutes }
    }
}

impl std::fmt::Display for Time {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let hours = self.minutes / 60;
        let mins = self.minutes % 60;
        write!(f, "{:02}:{:02}", hours, mins)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Duration {
    pub minutes: u16,
}

impl Duration {
    pub fn new(minutes: u16) -> Self {
        Duration { minutes }
    }
}

impl fmt::Display for Duration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut n = self.minutes;
        if n == 0 {
            write!(f, "0m")?;
        } else {
            if n >= 60 {
                write!(f, "{}h", n / 60)?;
                n %= 60;
            }
            if n > 0 {
                write!(f, "{}m", n)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Days {
    pub days: u8,
}

impl Days {
    pub fn parse(weekday_raw: &str) -> Result<Self> {
        let mut days = 0;
        for day in weekday_raw.chars() {
            match day {
                'm' | 'M' => days |= 0b0000001,
                't' | 'T' => days |= 0b0000010,
                'w' | 'W' => days |= 0b0000100,
                'r' | 'R' => days |= 0b0001000,
                'f' | 'F' => days |= 0b0010000,
                's' | 'S' => days |= 0b0100000,
                'u' | 'U' => days |= 0b1000000,
                _ => return Err(format!("Unknown day of week in {}: I only understand mtwrfsu", weekday_raw).into()),
            }
        }
        Ok(Days { days })
    }

    pub fn len(&self) -> usize {
        let mut count = 0;
        for day in 0..7 {
            if self.days & (1 << day) != 0 {
                count += 1;
            }
        }
        count
    }

    pub fn is_empty(&self) -> bool {
        self.days == 0
    }

    pub fn contains(&self, day: u8) -> bool {
        self.days & (1 << day) != 0
    }

    pub fn intersect(&self, other: &Self) -> Self {
        Days { days: self.days & other.days }
    }
}

impl fmt::Display for Days {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let letters = ['M', 'T', 'W', 'R', 'F', 'S', 'U'];
        for day in 0..7 {
            if self.days & (1 << day) != 0 {
                write!(f, "{}", letters[day as usize])?;
            }
        }
        Ok(())
    }
}

pub struct DaysIter {
    days: u8,
    current_day: u8,
}

impl Iterator for DaysIter {
    type Item = u8;

    fn next(&mut self) -> Option<Self::Item> {
        // Check all remaining bits
        while self.current_day < 7 {
            let day = self.current_day;
            self.current_day += 1;

            // If this bit is set, return the day
            if self.days & (1 << day) != 0 {
                return Some(day);
            }
        }
        None
    }
}

impl IntoIterator for Days {
    type Item = u8;
    type IntoIter = DaysIter;

    fn into_iter(self) -> Self::IntoIter {
        DaysIter { days: self.days, current_day: 0 }
    }
}

impl fmt::Display for Room {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.name)
    }
}

impl fmt::Display for TimeSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.name)
    }
}

impl fmt::Display for Faculty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.name)?;
        if !self.sections.is_empty() {
            write!(f, " assigned[")?;
            let mut sep = "";
            for elt in &self.sections {
                write!(f, "{sep}{elt}")?;
                sep = ",";
            }
            write!(f, "]")?;
        }
        Ok(())
    }
}

impl Faculty {
    pub fn debug(&self, input: &Input) -> String {
        let mut s = String::new();

        write!(&mut s, "{}", self.name).unwrap();
        if !self.sections.is_empty() {
            write!(&mut s, " assigned: ").unwrap();
            let mut sep = "";
            for &elt in &self.sections {
                write!(&mut s, "{}{}", sep, input.sections[elt].name).unwrap();
                sep = ", ";
            }
        }

        s
    }
}
