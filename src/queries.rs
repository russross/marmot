//! Snapshot-local adjacency and selection over the public record projection.
mod footnotes;

use crate::relationships::ListingSelectors;
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

type Set = BTreeSet<usize>;
type Edges = BTreeMap<&'static str, BTreeMap<usize, Set>>;
type Result<T> = std::result::Result<T, String>;

fn projected_multiset(rows: &mut [Json]) {
    for row in rows.iter_mut() {
        if let Some(map) = row.as_object_mut() {
            for value in map.values_mut() {
                if let Some(included) = value.as_array_mut() {
                    projected_multiset(included);
                }
            }
        }
    }
    if rows.first().is_some_and(|r| matches!(r["ref"]["kind"].as_str(), Some("violation"))) {
        for row in rows.iter_mut() {
            row["ref"]["key"] = Json::Null;
        }
        rows.sort_by_cached_key(Json::to_string);
    }
}

/// A JSON array frames the components. Preserve array order and sort object keys recursively.
pub fn checksum(domain: &str, mut payload: Json) -> String {
    payload.sort_all_objects();
    if domain == "marmot-read-v1"
        && payload[1]["op"] == "query"
        && let Some(rows) = payload[2].as_array_mut()
    {
        projected_multiset(rows);
    }
    let mut hash = Sha256::new();
    hash.update((domain.len() as u64).to_be_bytes());
    hash.update(domain.as_bytes());
    hash.update(payload.to_string().as_bytes());
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub struct Graph {
    fields: Json,
    links: Json,
    rows: Vec<Json>,
    by_key: BTreeMap<String, usize>,
    edges: Vec<Edges>,
}
fn key(r: &Json) -> String {
    json!([r["kind"], r["department"], r["program"], r["key"]]).to_string()
}
fn strings(v: &Json) -> impl Iterator<Item = &str> {
    v.as_array().into_iter().flatten().filter_map(Json::as_str)
}
fn string(v: &Json) -> Result<&str> {
    v.as_str().ok_or_else(|| "Expected string".into())
}
fn list(v: &Json) -> Result<&Vec<Json>> {
    v.as_array().ok_or_else(|| "Expected array".into())
}
fn index(rows: &[Json]) -> Vec<Edges> {
    let mut links = vec![Edges::new(); rows.len()];
    let mut ids = BTreeMap::new();
    let mut types = BTreeMap::<&str, Vec<usize>>::new();
    for (i, row) in rows.iter().enumerate() {
        let r = &row["ref"];
        let kind = r["kind"].as_str().unwrap_or_default();
        types.entry(kind).or_default().push(i);
        ids.insert((kind, r["key"].as_str().unwrap_or_default(), r["department"].as_str(), r["program"].as_str()), i);
    }
    let get = |kind: &str, k: &str| ids.get(&(kind, k, None, None)).copied();
    let nodes = |kind: &str| types.get(kind).into_iter().flatten().copied();
    let mut link = |i: usize, name: &'static str, j: Option<usize>, back: &'static str, why: Option<usize>| {
        if let Some(j) = j {
            for (a, e, b) in [(i, name, j), (j, back, i)] {
                if !e.is_empty() {
                    links[a].entry(e).or_default().entry(b).or_default().extend(why);
                }
            }
        }
    };
    for (i, row) in rows.iter().enumerate() {
        let r = &row["ref"];
        let v = &row["value"];
        let k = r["key"].as_str().unwrap_or_default();
        let field = |f: &str| v[f].as_str().unwrap_or_default();
        let owner = k.rsplit_once('.').map_or(k, |x| x.0);
        match r["kind"].as_str().unwrap_or_default() {
            "footnote" => link(i, "listing", get("section", field("section")), "footnotes", None),
            "section" => {
                if let Some(course) = get("course", field("course"))
                    && let Some(d) = rows[course]["value"]["department"].as_str()
                {
                    link(i, "owner", get("department", d), "sections", None);
                }
                link(i, "offering", get("course", field("course")), "sections", None);
                for f in strings(&v["faculty"]) {
                    link(i, "instructors", get("faculty", f), "teaches", None)
                }
            }
            "faculty" => {
                link(i, "home", get("department", field("department")), "faculty", None);
                for name in ["preferences", "availability", "workload"] {
                    link(i, name, get(name, k), "", None)
                }
            }
            "course" => link(i, "owner", get("department", field("department")), "courses", None),
            "program" => link(i, "owner", get("department", field("department")), "programs", None),
            "anti_conflict" => link(i, "program", get("program", field("program")), "antiConflicts", None),
            "student_group" | "conflict_group" => {
                let Some(p) = get("program", field("program")) else { continue };
                let student = r["kind"] == "student_group";
                link(i, "program", Some(p), if student { "students" } else { "conflicts" }, None);
                for name in strings(&v["includes"]) {
                    link(
                        i,
                        "includes",
                        ids.get(&("conflict_group", name, Some(field("department")), Some(field("program")))).copied(),
                        "includedBy",
                        None,
                    );
                }
                let selectors = ListingSelectors {
                    courses: strings(&v["courses"])
                        .chain(v["requirements"].as_array().into_iter().flatten().flat_map(|q| strings(&q["courses"])))
                        .collect(),
                    explicit: strings(&v["sections"]).collect(),
                };
                for c in &selectors.courses {
                    link(p, "courses", get("course", c), "programs", Some(i))
                }
                for j in nodes("section") {
                    let s = &rows[j]["value"];
                    let course = s["course"].as_str().unwrap_or_default();
                    if selectors.selects(s["code"].as_str().unwrap_or_default(), course) {
                        link(p, "sections", Some(j), "programs", Some(i));
                        link(p, "courses", get("course", course), "programs", Some(i));
                    }
                }
            }
            "section_meeting" | "meeting" => {
                if r["kind"] == "meeting" {
                    link(i, "owner", get("section", owner), "ownedMeetings", None);
                } else {
                    link(i, "listing", get("section", owner), "memberships", None);
                    link(i, "physical", get("meeting", field("meeting")), "memberships", None);
                }
                for (names, edge, kind) in [
                    ("rooms", "explicitRooms", "room"),
                    ("slots", "explicitSlots", "slot"),
                    ("room_tags", "roomTags", "room_tag"),
                    ("slot_tags", "slotTags", "slot_tag"),
                ] {
                    for name in strings(&v[names]) {
                        link(i, edge, get(kind, name), "", None);
                    }
                }
            }
            "room_tag" => {
                for room in strings(&v["rooms"]) {
                    link(i, "rooms", get("room", room), "tags", None);
                }
            }
            "slot_tag" => {
                for slot in strings(&v["slots"]) {
                    link(i, "slots", get("slot", slot), "tags", None);
                }
            }
            "availability" => {
                for slot in strings(&v["blocked_slots"]) {
                    link(i, "blockedSlots", get("slot", slot), "", None);
                }
            }
            "violation" => {
                for meeting in strings(&v["meetings"]) {
                    link(i, "meetings", get("meeting", meeting), "violations", None);
                }
            }
            "section_conflict" => {
                let mut meetings = strings(&v["first_meetings"]).chain(strings(&v["second_meetings"])).peekable();
                if meetings.peek().is_none() {
                    // Only a direct pair stores physical keys in the two endpoints.
                    for meeting in [field("first"), field("second")] {
                        link(i, "meetings", get("meeting", meeting), "conflicts", None);
                    }
                } else {
                    for meeting in meetings {
                        link(i, "meetings", get("meeting", meeting), "conflicts", None);
                    }
                }
            }
            "effective_assignment" => {
                link(i, "physical", get("meeting", k), "effectiveAssignment", None);
                for f in ["slot", "room"] {
                    link(i, f, get(f, field(f)), "", None);
                }
            }
            "prepared_join" => {
                link(i, "schedule", get("meeting", field("schedule")), "join", None);
                link(i, "manager", get("department", field("manager")), "", None);
                for member in strings(&v["members"]) {
                    link(i, "components", get("section_meeting", member), "join", None);
                }
            }
            "prepared_meeting" => {
                link(i, "source", get("meeting", k), "prepared", None);
                for (field, name, target, back) in [
                    ("rooms", "eligibleRooms", "room", "eligibleMeetings"),
                    ("slots", "eligibleSlots", "slot", "eligibleMeetings"),
                    ("faculty", "attendees", "faculty", "attends"),
                    ("preference_faculty", "preferenceFaculty", "faculty", "preferenceMeetings"),
                ] {
                    for t in strings(&v[field]) {
                        link(i, name, get(target, t), back, None)
                    }
                }
            }
            "room" => {
                link(i, "building", get("building", field("building")), "rooms", None);
                if strings(&v["departments"]).next().is_none() {
                    for j in nodes("department") {
                        link(i, "allocatedTo", Some(j), "allocatedRooms", None)
                    }
                }
                for d in strings(&v["departments"]) {
                    link(i, "allocatedTo", get("department", d), "allocatedRooms", None)
                }
            }
            "assignment" => {
                link(i, "physical", get("meeting", k), "assignment", None);
                for f in ["slot", "room"] {
                    link(i, f, get(f, field(f)), "", None)
                }
            }
            _ => {}
        }
    }
    for i in nodes("conflict_group") {
        let mut visited = Set::new();
        let mut pending = vec![i];
        while let Some(g) = pending.pop() {
            if !visited.insert(g) {
                continue;
            }
            if let Some(includes) = links[g].get("includes") {
                pending.extend(includes.keys().copied());
            }
        }
        visited.remove(&i);
        for g in visited {
            links[i].entry("descendants").or_default().entry(g).or_default();
        }
    }
    links
}
impl Graph {
    pub fn new(fields: Json, links: Json, mut rows: Vec<Json>) -> Self {
        if fields.get("footnote").is_some() {
            rows.extend(footnotes::derive(&rows));
        }
        let mut occurrences = BTreeMap::new();
        for row in &mut rows {
            if row["ref"]["kind"] == "violation" {
                let id = checksum("marmot-derived-v1", json!([row["ref"]["kind"], row["value"]]));
                let n = occurrences.entry(id.clone()).or_insert(0usize);
                row["ref"]["key"] = json!(format!("{id}/{n}"));
                *n += 1;
            }
        }
        rows.sort_by_cached_key(|r| key(&r["ref"]));
        let by_key = rows.iter().enumerate().map(|(i, r)| (key(&r["ref"]), i)).collect();
        let edges = index(&rows);
        Self { fields, links, rows, by_key, edges }
    }
    fn target(&self, k: &str, e: &str) -> Result<&str> {
        self.links[k][e].as_str().ok_or_else(|| format!("Unknown edge {k}.{e}"))
    }
    fn field(&self, k: &str, f: &str) -> Result<&str> {
        self.fields[k][f].as_str().ok_or_else(|| format!("Unknown field {k}.{f}"))
    }
    pub fn explain(&self, a: &Json, e: &str, b: &Json) -> Result<Json> {
        if self.target(string(&a["kind"])?, e)? != string(&b["kind"])? {
            return Err("Wrong endpoint".into());
        }
        let sources = self
            .by_key
            .get(&key(a))
            .and_then(|i| self.edges[*i].get(e))
            .and_then(|targets| targets.get(self.by_key.get(&key(b))?));
        Ok(
            json!({"present":sources.is_some(),"sources":sources.into_iter().flatten().map(|i|&self.rows[*i]["ref"]).collect::<Vec<_>>()}),
        )
    }
    fn select(&self, q: &Json) -> Result<(String, Set)> {
        let start = &q["from"];
        let mut k = string(&start["kind"])?.to_owned();
        if !self.fields[&k].is_object() {
            return Err("Unknown kind".into());
        }
        let mut result: Set = if let Some(value) = start.get("key") {
            if string(value)?.trim().is_empty()
                || matches!(k.as_str(), "conflict_group" | "student_group" | "anti_conflict")
                    && (!start["department"].is_string() || !start["program"].is_string())
            {
                return Err("Incomplete key".into());
            }
            self.by_key.get(&key(start)).copied().into_iter().collect()
        } else {
            self.rows.iter().enumerate().filter_map(|(i, r)| (r["ref"]["kind"] == k).then_some(i)).collect()
        };
        for step in list(&q["steps"])? {
            if let Some(edge) = step.get("via") {
                let e = string(edge)?;
                k = self.target(&k, e)?.to_owned();
                result = result
                    .into_iter()
                    .flat_map(|i| self.edges[i].get(e).into_iter().flat_map(|m| m.keys().copied()))
                    .collect();
            } else if let Some(edge) = step.get("exists") {
                let e = string(edge)?;
                let (kind, other) = self.select(&step["other"])?;
                if self.target(&k, e)? != kind {
                    return Err("Wrong existential target".into());
                }
                result.retain(|i| self.edges[*i].get(e).is_some_and(|m| m.keys().any(|j| other.contains(j))));
            } else if let Some(p) = step.get("prefix") {
                let f = string(&p["field"])?;
                let value = string(&p["value"])?;
                if !self.field(&k, f)?.starts_with("string") {
                    return Err("Expected string field".into());
                }
                result.retain(|i| self.rows[*i]["value"][f].as_str().is_some_and(|s| s.starts_with(value)));
            } else if let Some(p) = step.get("where") {
                let f = string(&p["field"])?;
                let ty = self.field(&k, f)?;
                let op = ["eq", "lt", "gt", "le", "ge"]
                    .into_iter()
                    .find(|op| p.get(*op).is_some())
                    .ok_or("Missing comparison")?;
                let x = &p[op];
                if !ty.split(" | ").any(|t| match x {
                    Json::Null => t == "null",
                    Json::Bool(_) => t == "boolean",
                    Json::String(_) => t == "string",
                    Json::Number(_) => t == "number",
                    Json::Array(_) => t.ends_with("[]"),
                    Json::Object(_) => t.starts_with('{'),
                }) || op != "eq" && !x.is_number() && !x.is_string()
                {
                    return Err(format!("Invalid comparison for {k}.{f}"));
                }
                result.retain(|i| {
                    let y = &self.rows[*i]["value"][f];
                    if op == "eq" {
                        return y == x;
                    }
                    let order = if let (Some(a), Some(b)) = (y.as_f64(), x.as_f64()) {
                        a.partial_cmp(&b)
                    } else {
                        y.as_str().zip(x.as_str()).map(|(a, b)| a.cmp(b))
                    };
                    order.is_some_and(|o| match op {
                        "gt" => o.is_gt(),
                        "ge" => o.is_ge(),
                        "lt" => o.is_lt(),
                        _ => o.is_le(),
                    })
                });
            } else {
                let (kind, other) = self.select(&step["other"])?;
                if k != kind {
                    return Err("Incompatible selections".into());
                }
                result = match string(&step["op"])? {
                    "intersect" => &result & &other,
                    "union" => &result | &other,
                    "difference" => &result - &other,
                    _ => return Err("Unknown operation".into()),
                };
            }
        }
        Ok((k, result))
    }
    fn names(&self, k: &str, q: &Json) -> Result<Vec<String>> {
        list(q)?
            .iter()
            .map(|f| {
                let f = string(f)?;
                self.field(k, f)?;
                Ok(f.to_owned())
            })
            .collect()
    }
    fn project(&self, i: usize, names: &[String]) -> Json {
        let row = &self.rows[i];
        let fields: Json = names.iter().map(|f| (f.clone(), row["value"][f].clone())).collect();
        json!({"ref":row["ref"],"fields":fields})
    }
    pub fn query(&self, q: &Json) -> Result<Json> {
        let (k, result) = self.select(q)?;
        if q["count"] == true {
            return Ok(json!([result.len()]));
        }
        let names = if let Some(fs) = q.get("select") {
            self.names(&k, fs)?
        } else {
            self.fields[&k].as_object().ok_or("Unknown kind")?.keys().cloned().collect()
        };
        let mut includes = Vec::new();
        if let Some(inc) = q.get("include") {
            for (e, fs) in inc.as_object().ok_or("Expected include object")? {
                includes.push((e, self.names(self.target(&k, e)?, fs)?));
            }
        }
        let mut out = Vec::new();
        for i in result {
            let mut row = self.project(i, &names);
            for (e, fs) in &includes {
                row[e.as_str()] = Json::Array(
                    self.edges[i]
                        .get(e.as_str())
                        .into_iter()
                        .flat_map(|m| m.keys().map(|j| self.project(*j, fs)))
                        .collect(),
                );
            }
            out.push(row);
        }
        Ok(Json::Array(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_receipt_vector() {
        let payload = json!(["Fall", {"query":{"steps":[],"from":{"kind":"section"}},"op":"query"}, []]);
        assert_eq!(
            checksum("marmot-read-v1", payload),
            "c5ad4d065c6da86b1384516c2467f0fc64c5302464f5b38102bea6b0b2239c82"
        );
    }

    #[test]
    fn receipt_equality() {
        let row = |key: &str| json!({"ref":{"kind":"violation","key":key},"fields":{"priority":3}});
        let digest = |rows: Json| checksum("marmot-read-v1", json!(["Fall",{"op":"query"},rows]));
        assert_eq!(digest(json!([row("a")])), digest(json!([row("b")])));
        assert_ne!(digest(json!([row("a")])), digest(json!([row("a"), row("b")])));
    }

    #[test]
    fn conflict_traversal_links_physical_and_grouped_pairs_in_both_directions() {
        let graph = Graph::new(
            json!({"meeting":{}, "section_conflict":{}}),
            json!({"meeting":{"conflicts":"section_conflict"}, "section_conflict":{"meetings":"meeting"}}),
            vec![
                json!({"ref":{"kind":"meeting","key":"A.1"},"value":{}}),
                json!({"ref":{"kind":"meeting","key":"A.2"},"value":{}}),
                json!({"ref":{"kind":"meeting","key":"B.1"},"value":{}}),
                json!({"ref":{"kind":"section_conflict","key":"pair"},"value":{
                    "first":"A.1","second":"A.2","first_meetings":[],"second_meetings":[],"priority":0
                }}),
                json!({"ref":{"kind":"section_conflict","key":"group"},"value":{
                    "first":"A","second":"B","first_meetings":["A.1","A.2"],"second_meetings":["B.1"],"priority":3
                }}),
            ],
        );
        let targets = |kind: &str, key: &str, via: &str| {
            let q = json!({"from":{"kind":kind,"key":key},"steps":[{"via":via}],"select":[]});
            let rows = graph.query(&q).unwrap();
            rows.as_array().unwrap().iter().map(|row| row["ref"]["key"].clone()).collect::<Vec<_>>()
        };
        assert_eq!(targets("section_conflict", "pair", "meetings"), ["A.1", "A.2"]);
        assert_eq!(targets("section_conflict", "group", "meetings"), ["A.1", "A.2", "B.1"]);
        assert_eq!(targets("meeting", "A.1", "conflicts"), ["group", "pair"]);
        assert_eq!(targets("meeting", "A.2", "conflicts"), ["group", "pair"]);
        assert_eq!(targets("meeting", "B.1", "conflicts"), ["group"]);
    }

    #[test]
    fn existential_filter_and_source_evidence() {
        let graph = Graph::new(
            json!({"section":{"code":"string"},"program":{"name":"string"}}),
            json!({"program":{"sections":"section"},"section":{"programs":"program"}}),
            vec![
                json!({"ref":{"kind":"section","key":"A-1"},"value":{"course":"A","code":"A-1"}}),
                json!({"ref":{"kind":"section","key":"A-2"},"value":{"course":"A","code":"A-2"}}),
                json!({"ref":{"kind":"program","key":"P"},"value":{"name":"P"}}),
                json!({"ref":{"kind":"conflict_group","department":"D","program":"P","key":"G"},"value":{"program":"P","sections":["A-1"]}}),
            ],
        );
        let q = json!({"from":{"kind":"section"},"steps":[{"exists":"programs","other":{"from":{"kind":"program","key":"P"},"steps":[]}}],"select":["code"]});
        assert_eq!(graph.query(&q).unwrap(), json!([{"ref":{"kind":"section","key":"A-1"},"fields":{"code":"A-1"}}]));
        let why = graph
            .explain(&json!({"kind":"section","key":"A-1"}), "programs", &json!({"kind":"program","key":"P"}))
            .unwrap();
        assert_eq!(why["sources"][0]["key"], "G");
    }
}
