//! A course selector covers its listings. A listing selector never selects its siblings.
use crate::wire::record::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct ListingSelectors<'a> {
    pub courses: BTreeSet<&'a str>,
    pub explicit: BTreeSet<&'a str>,
}

impl ListingSelectors<'_> {
    pub fn selects(&self, code: &str, course: &str) -> bool {
        self.explicit.contains(code) || self.courses.contains(course)
    }
}

#[cfg(test)]
mod tests {
    use super::ListingSelectors;
    #[test]
    fn explicit_membership_does_not_expand_back_through_course() {
        let selectors = ListingSelectors { courses: ["A"].into(), explicit: ["B-01"].into() };
        assert!(selectors.selects("A-02", "A"));
        assert!(selectors.selects("B-01", "B"));
        assert!(!selectors.selects("B-02", "B"));
    }
}

#[derive(Default)]
pub struct Programs {
    listings: BTreeMap<String, (String, Vec<String>)>,
    groups: BTreeMap<String, Vec<String>>,
}
impl Programs {
    pub fn build<'a>(values: impl Iterator<Item = &'a Value>) -> Self {
        let mut result = Self::default();
        let mut programs = BTreeMap::<&str, ListingSelectors>::new();
        for value in values {
            match value {
                Value::Section(s) => {
                    result.listings.insert(s.code.clone(), (s.course.clone(), Vec::new()));
                }
                Value::ConflictGroup(g) => {
                    let selectors = programs.entry(&g.program).or_default();
                    selectors.courses.extend(g.courses.iter().map(String::as_str));
                    selectors.explicit.extend(g.sections.iter().map(String::as_str));
                    result.groups.insert(g.program.clone(), vec![g.program.clone()]);
                }
                Value::AntiConflict(g) => {
                    result.groups.insert(g.program.clone(), vec![g.program.clone()]);
                }
                Value::StudentGroup(g) => {
                    programs
                        .entry(&g.program)
                        .or_default()
                        .courses
                        .extend(g.requirements.iter().flat_map(|r| r.courses.iter().map(String::as_str)));
                    result.groups.insert(g.program.clone(), vec![g.program.clone()]);
                }
                _ => {}
            }
        }
        for (code, (course, selected)) in &mut result.listings {
            for (name, selectors) in &programs {
                if selectors.selects(code, course) {
                    selected.push((*name).to_owned());
                }
            }
        }
        result
    }

    pub fn for_resource(&self, key: &str) -> (&[String], Option<&str>) {
        let Some((kind, key)) = key.split_once('/') else { return (&[], None) };
        let listing = match kind {
            "section" => key,
            "meeting" | "section_meeting" | "assignment" => key.rsplit_once('.').map_or(key, |p| p.0),
            "student_group" | "conflict_group" | "anti_conflict" => {
                return (key.split('\0').nth(1).and_then(|n| self.groups.get(n)).map_or(&[], Vec::as_slice), None);
            }
            _ => return (&[], None),
        };
        self.listings
            .get(listing)
            .map_or((&[], None), |(course, programs)| (programs.as_slice(), course.split_once(' ').map(|p| p.0)))
    }
}
