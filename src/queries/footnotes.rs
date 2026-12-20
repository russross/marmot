//! Derived explanations for section viewers. Never infer a cross-list from a collision.
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, BTreeSet};

fn listing(code: &str) -> Option<&str> {
    code.rsplit_once('.').map(|(section, _)| section)
}

pub(super) fn derive(rows: &[Json]) -> Vec<Json> {
    let mut cross = BTreeSet::new();
    let mut contained = BTreeMap::new();
    let mut managers = BTreeMap::new();
    let mut constrained = BTreeSet::new();
    let mut participants = BTreeMap::<&str, BTreeSet<&str>>::new();
    let mut components = BTreeMap::<&str, BTreeSet<&str>>::new();
    let mut out = Vec::new();
    let mut note = |section: &str, kind: &str, source: &str, summary: String, detail: String, peers: Vec<&str>| {
        let related: Vec<_> = peers.iter().map(|key| json!({"kind":"section","key":key})).collect();
        out.push(json!({
            "ref":{"kind":"footnote","key":json!([section,kind,source]).to_string()},
            "value":{"section":section,"kind":kind,"summary":summary,"detail":detail,"related":related}
        }));
    };
    for row in rows {
        let v = &row["value"];
        let Some(code) = v["code"].as_str() else { continue };
        match row["ref"]["kind"].as_str() {
            Some("meeting") => {
                if v["cross_listed"] == true {
                    cross.insert(code);
                }
                if let Some(manager) = v["manager"].as_str() {
                    managers.insert(code, manager);
                }
            }
            Some("section_meeting") => {
                let (Some(section), Some(meeting)) = (listing(code), v["meeting"].as_str()) else { continue };
                if ["slots", "rooms", "slot_tags", "room_tags"]
                    .iter()
                    .any(|key| v[key].as_array().is_some_and(|items| !items.is_empty()))
                {
                    constrained.insert(meeting);
                }
                if v["contained"] == true {
                    contained.insert(meeting, section);
                }
                participants.entry(meeting).or_default().insert(section);
                components.entry(section).or_default().insert(meeting);
                let mut effects = Vec::new();
                for (field, text) in [
                    ("counts_toward_contact", "excluded from contact minutes"),
                    ("within_section", "excluded from within-section conflicts"),
                    ("participates_in_curriculum", "excluded from curriculum conflicts"),
                    ("participates_in_matching", "excluded from exact-time matching"),
                ] {
                    if v[field] == false {
                        effects.push(text);
                    }
                }
                if v["attending_faculty"].is_object() {
                    effects.push("uses a separate attendance roster");
                }
                if !effects.is_empty() {
                    let reason = v["reason"].as_str().unwrap_or_default().trim();
                    note(
                        section,
                        "participation",
                        code,
                        "Special meeting participation".into(),
                        format!("One meeting is configured as follows. {}. {reason}", effects.join(", "))
                            .trim()
                            .to_owned(),
                        vec![],
                    );
                }
            }
            _ => {}
        }
    }
    for (meeting, members) in &participants {
        if members.len() < 2 {
            continue;
        }
        for &section in members {
            let peers: Vec<_> = members.iter().copied().filter(|p| *p != section).collect();
            let mut detail = "The participating sections use the same time and room for this component.".to_owned();
            if constrained.contains(meeting) {
                detail.push_str(" Only times and rooms allowed by every section are eligible.");
            }
            if let Some(manager) = managers.get(meeting) {
                detail.push_str(&format!(" {manager} manages scheduling."));
            }
            if let Some(short) = contained.get(meeting) {
                let mut detail = format!(
                    "On every day {short} meets, both classes start together in the same room. {short} may finish earlier or meet on fewer days. Schedule both together."
                );
                if let Some(manager) = managers.get(meeting) {
                    detail.push_str(&format!(" {manager} manages scheduling."));
                }
                note(
                    section,
                    "shared_meeting",
                    meeting,
                    format!("Shares a start time and room with {}.", peers.join(", ")),
                    detail,
                    peers,
                );
                continue;
            }
            if cross.contains(meeting) {
                detail.push_str(
                    " Each registration keeps its own teaching assignments, workload and curriculum requirements.",
                );
                note(
                    section,
                    "cross_listing",
                    meeting,
                    format!("Cross-listed with {}.", peers.join(", ")),
                    detail,
                    peers,
                );
                continue;
            }
            if components[section].iter().any(|m| participants[m].len() == 1) {
                detail.push_str(" This section also has a separately scheduled meeting.");
            }
            note(
                section,
                "shared_meeting",
                meeting,
                format!("Shares one meeting with {}.", peers.join(", ")),
                detail,
                peers,
            );
        }
    }
    for (section, meetings) in components {
        if meetings.len() > 1 && meetings.iter().all(|m| participants[m].len() == 1) {
            note(
                section,
                "multiple_meetings",
                section,
                format!("{} separate meetings.", meetings.len()),
                "Each meeting has its own scheduling options and placement.".into(),
                vec![],
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cross_listings_are_symmetric_and_distinct_from_shared_components() {
        let link = |code: &str| json!({"ref":{"kind":"section_meeting"},"value":{"code":code,"meeting":"A.1"}});
        let rows = [
            link("A.1"),
            link("B.1"),
            link("C.1"),
            json!({"ref":{"kind":"meeting"},"value":{"code":"A.1","cross_listed":true}}),
        ];
        let notes = derive(&rows);
        assert_eq!(notes.len(), 3);
        assert_eq!(notes[0]["value"]["summary"], "Cross-listed with B, C.");
        assert_eq!(notes[2]["value"]["summary"], "Cross-listed with A, B.");
        assert_eq!(notes[2]["value"]["related"][0], json!({"kind":"section","key":"A"}));
    }
}
