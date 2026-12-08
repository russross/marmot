//! Scheduling transactions and publication of their natural-key snapshot.
use crate::store::{Change, CommitError, Records, Store};
use crate::sync::wire::record::Value;
use crate::sync::wire::scheduling_server::Scheduling;
use crate::sync::wire::{CommitRequest, Leaf, Path, Record, Root};
use crate::sync::{Published, SyncService};
use prost::Message;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path as FilePath;
use std::sync::Arc;
use tokio::sync::watch;
use tonic::{Request, Response, Status};

#[derive(Clone)]
pub struct SchedulingService {
    store: Arc<Store>,
    publisher: watch::Sender<Arc<Published>>,
}

impl SchedulingService {
    pub fn open(path: &FilePath) -> Result<(Self, SyncService), CommitError> {
        let store = Store::open(path)?;
        let (publisher, sync) = SyncService::new(prepare(&store.records()?, &BTreeSet::new())?);
        Ok((Self { store: Arc::new(store), publisher }, sync))
    }

    pub fn audit(&self, directory: &FilePath) -> Result<bool, CommitError> {
        self.store.audit(
            |records| prepare(records, &BTreeSet::new()),
            |published, rebuilt| save_audit(directory, published, rebuilt),
            &self.publisher,
        )
    }
}

#[tonic::async_trait]
impl Scheduling for SchedulingService {
    async fn commit(&self, request: Request<CommitRequest>) -> Result<Response<Root>, Status> {
        let service = self.clone();
        let request = request.into_inner();
        tokio::task::spawn_blocking(move || service.commit_request(request))
            .await
            .map_err(|error| Status::internal(format!("scheduling worker failed: {error}")))?
            .map(Response::new)
    }
}

impl SchedulingService {
    fn commit_request(&self, request: CommitRequest) -> Result<Root, Status> {
        let request_identity = request.encode_to_vec();
        let metadata = request.solve_metadata;
        let review = request.score_review;
        if review.as_ref().is_some_and(|review| review.expected_delta.len() != crate::score::PRIORITY_LEVELS) {
            return Err(Status::invalid_argument("score delta must have one count per priority"));
        }
        let mut changes = Vec::new();
        let mut renames = Vec::new();
        for edit in request.changes {
            if edit.rename {
                let (source, target, rename) = rename(edit).map_err(status)?;
                changes.extend([source, target]);
                renames.push(rename);
            } else {
                changes.push(change(edit).map_err(status)?);
            }
        }
        let assignments: BTreeSet<_> = changes
            .iter()
            .filter_map(|change| {
                change.key.strip_prefix(b"assignment/".as_slice()).and_then(|key| std::str::from_utf8(key).ok())
            })
            .collect();
        let hash = self
            .store
            .commit(
                &request.operation_id,
                &changes,
                &request_identity,
                |base, records| {
                    // Start from proposed inputs and restore old assignments
                    // before applying the same identity rewrites to both states.
                    let baseline = if review.is_some() {
                        if !records.contains_key(b"placement".as_slice())
                            || (assignments.is_empty() && base.contains_key(b"placement".as_slice()))
                        {
                            return Err(invalid("score review requires a placement write"));
                        }
                        let mut baseline = records.clone();
                        baseline.retain(|key, _| !key.starts_with(b"assignment/") && key != b"solve_metadata");
                        baseline.extend(
                            base.iter()
                                .filter(|(key, _)| key.starts_with(b"assignment/"))
                                .map(|(key, value)| (key.clone(), value.clone())),
                        );
                        cascade(&mut baseline, &renames)?;
                        Some(prepare(&baseline, &BTreeSet::new())?)
                    } else {
                        None
                    };
                    cascade(records, &renames)?;
                    let term = records
                        .get(b"term".as_slice())
                        .ok_or_else(|| invalid("create the term before editing its records"))?;
                    if !matches!(decode(term)?, Value::Term(term) if term.name == request.term) {
                        return Err(invalid("term does not match the database"));
                    }
                    if let Some(metadata) = metadata {
                        if !records.contains_key(b"placement".as_slice())
                            || (assignments.is_empty() && !changes.iter().any(|change| change.key == b"placement"))
                        {
                            return Err(invalid(
                                "placement metadata requires an assignment change or initial placement",
                            ));
                        }
                        records.insert(
                            b"solve_metadata".to_vec(),
                            Record { value: Some(Value::SolveMetadata(metadata)) }.encode_to_vec(),
                        );
                    } else if !assignments.is_empty() {
                        records.remove(b"solve_metadata".as_slice());
                    }
                    let next = prepare(records, &assignments)?;
                    if let (Some(review), Some(baseline)) = (review, baseline) {
                        let before = published_score(&baseline)?;
                        let after = published_score(&next)?;
                        let delta: Vec<_> = after.iter().zip(&before).map(|(a, b)| a - b).collect();
                        if delta != review.expected_delta {
                            let changed: Vec<_> = delta
                                .iter()
                                .zip(&review.expected_delta)
                                .enumerate()
                                .filter(|(_, (actual, expected))| actual != expected)
                                .map(|(priority, (actual, expected))| {
                                    format!("{priority}: expected {expected}, actual {actual}")
                                })
                                .collect();
                            return Err(CommitError::ScoreReview(format!(
                                "placement score delta changed at {}",
                                changed.join(", ")
                            )));
                        }
                    }
                    // Store the validated form so a reverted input edit
                    // cannot revive a certificate that was invalidated.
                    if let Some(leaf) = next.snapshot().leaves.iter().find(|leaf| {
                        leaf.path.as_ref().is_some_and(|path| {
                            path.keys.iter().any(|key| key == b"solve_metadata")
                                && path.keys.len() == 2
                                && path.keys[0] == b"prepared"
                        })
                    }) {
                        records.insert(b"solve_metadata".to_vec(), leaf.value.clone());
                    }
                    Ok(next)
                },
                &self.publisher,
            )
            .map_err(status)?;
        Ok(Root { hash })
    }
}

fn save_audit(directory: &FilePath, published: &Published, rebuilt: &Published) -> Result<(), CommitError> {
    use crate::sync::wire::SnapshotAudit;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    let artifact = SnapshotAudit {
        format_version: 1,
        published: Some(published.snapshot().clone()),
        rebuilt: Some(rebuilt.snapshot().clone()),
    };
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let path = directory.join(format!("snapshot-audit-{}-{timestamp}.pb", std::process::id()));
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(directory)?;
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
        file.write_all(&artifact.encode_to_vec())?;
        file.sync_all()
    };
    write().map_err(|error| invalid(format!("could not capture {}: {error}", path.display())))?;
    eprintln!("snapshot audit mismatch captured at {}", path.display());
    Ok(())
}

fn invalid(message: impl Into<String>) -> CommitError {
    CommitError::Invalid(message.into())
}

fn status(error: CommitError) -> Status {
    match error {
        CommitError::Conflict(keys) => Status::aborted(format!(
            "before-values differ for {}",
            keys.iter().map(|key| String::from_utf8_lossy(key)).collect::<Vec<_>>().join(", ")
        )),
        CommitError::ScoreReview(message) => Status::aborted(message),
        CommitError::Invalid(message) => Status::invalid_argument(message),
        CommitError::Storage(error) => {
            eprintln!("scheduling storage error: {error}");
            Status::internal("scheduling storage error")
        }
    }
}

fn change(change: crate::sync::wire::Change) -> Result<Change, CommitError> {
    let before = change.before.map(canonical).transpose()?;
    let after = change.after.map(canonical).transpose()?;
    let (key, _) = before.as_ref().or(after.as_ref()).ok_or_else(|| invalid("empty change"))?;
    if let Some((other, _)) = &after
        && other != key
    {
        return Err(invalid("record keys differ"));
    }
    if matches!(key.as_slice(), b"term" | b"placement") && before.is_some() {
        return Err(invalid("term and placement markers are created once"));
    }
    Ok(Change { key: key.clone(), before: before.map(|(_, bytes)| bytes), after: after.map(|(_, bytes)| bytes) })
}

enum Rename {
    Section(String, String),
    Faculty(String, String),
    Room(String, String),
    Slot(String, String),
    Course(String, String),
    RoomTag(String, String),
    SlotTag(String, String),
    Department(String, String),
    Program(String, String),
    Building(String, String),
    CourseFormat(String, String),
}

fn rename(edit: crate::sync::wire::Change) -> Result<(Change, Change, Rename), CommitError> {
    let before = edit.before.ok_or_else(|| invalid("rename requires a source before-value"))?;
    let after = edit.after.ok_or_else(|| invalid("rename requires a destination value"))?;
    let direction = match (before.value.as_ref(), after.value.as_ref()) {
        (Some(Value::Section(old)), Some(Value::Section(new))) => Rename::Section(old.code.clone(), new.code.clone()),
        (Some(Value::Faculty(old)), Some(Value::Faculty(new))) => Rename::Faculty(old.name.clone(), new.name.clone()),
        (Some(Value::Room(old)), Some(Value::Room(new))) => Rename::Room(old.name.clone(), new.name.clone()),
        (Some(Value::Slot(old)), Some(Value::Slot(new))) => Rename::Slot(old.name.clone(), new.name.clone()),
        (Some(Value::Course(old)), Some(Value::Course(new))) => Rename::Course(old.code.clone(), new.code.clone()),
        (Some(Value::RoomTag(old)), Some(Value::RoomTag(new))) => Rename::RoomTag(old.name.clone(), new.name.clone()),
        (Some(Value::SlotTag(old)), Some(Value::SlotTag(new))) => Rename::SlotTag(old.name.clone(), new.name.clone()),
        (Some(Value::Department(old)), Some(Value::Department(new))) => {
            Rename::Department(old.name.clone(), new.name.clone())
        }
        (Some(Value::Program(old)), Some(Value::Program(new))) => Rename::Program(old.name.clone(), new.name.clone()),
        (Some(Value::Building(old)), Some(Value::Building(new))) => {
            Rename::Building(old.name.clone(), new.name.clone())
        }
        (Some(Value::CourseFormat(old)), Some(Value::CourseFormat(new))) => {
            Rename::CourseFormat(old.name.clone(), new.name.clone())
        }
        _ => return Err(invalid("rename requires matching supported record types")),
    };
    let (old_key, old_value) = canonical(before)?;
    let (new_key, new_value) = canonical(after)?;
    if old_key == new_key {
        return Err(invalid("rename requires a new key"));
    }
    Ok((
        Change { key: old_key, before: Some(old_value), after: None },
        Change { key: new_key, before: None, after: Some(new_value) },
        direction,
    ))
}

fn cascade(records: &mut Records, renames: &[Rename]) -> Result<(), CommitError> {
    if renames.is_empty() {
        return Ok(());
    }
    let values = records
        .iter()
        .filter(|(key, _)| key.as_slice() != b"solve_metadata")
        .map(|(_, encoded)| decode(encoded))
        .collect::<Result<Vec<_>, _>>()?;
    let mut implicit = Vec::new();
    for rename in renames {
        for value in &values {
            match (rename, value) {
                (Rename::Course(old, new), Value::Section(section)) if &section.course == old => {
                    let number = section
                        .code
                        .strip_prefix(old)
                        .and_then(|tail| tail.strip_prefix('-'))
                        .ok_or_else(|| invalid(format!("section {} does not use its course key", section.code)))?;
                    implicit.push(Rename::Section(section.code.clone(), format!("{new}-{number}")));
                }
                (Rename::Room(old, new), Value::RoomTag(tag))
                    if &tag.name == old && tag.rooms.as_slice() == std::slice::from_ref(old) =>
                {
                    implicit.push(Rename::RoomTag(old.clone(), new.clone()));
                }
                (Rename::Slot(old, new), Value::SlotTag(tag))
                    if &tag.name == old && tag.slots.as_slice() == std::slice::from_ref(old) =>
                {
                    implicit.push(Rename::SlotTag(old.clone(), new.clone()));
                }
                _ => {}
            }
        }
    }
    let mut rewritten = BTreeMap::new();
    for mut value in values {
        // Rewrite references on the prospective values. A concurrent edit
        // that already committed is retained, including on dependent rows.
        for rename in renames.iter().chain(&implicit) {
            match (rename, &mut value) {
                (rename, Value::Preferences(list)) => rename_preferences(rename, list),
                (Rename::Section(old, new), Value::Assignment(assignment)) => {
                    replace(&mut assignment.section, old, new)
                }
                (Rename::Section(old, new), Value::Section(section)) => {
                    replace(&mut section.code, old, new);
                    for key in [&mut section.primary_section, &mut section.supplemental_for].into_iter().flatten() {
                        replace(key, old, new);
                    }
                }
                (Rename::Section(old, new), Value::ConflictGroup(group)) => replace_all(&mut group.sections, old, new),
                (Rename::Section(old, new), Value::AntiConflict(rule)) => {
                    replace(&mut rule.section, old, new);
                    replace_all(&mut rule.sections, old, new);
                }
                (Rename::Faculty(old, new), Value::Section(section)) => replace_all(&mut section.faculty, old, new),
                (Rename::Faculty(old, new), Value::Availability(availability)) => {
                    replace(&mut availability.faculty, old, new)
                }
                (Rename::Slot(old, new), Value::Availability(availability)) => {
                    replace_all(&mut availability.blocked_slots, old, new);
                }
                (Rename::Room(old, new), Value::Section(section)) => replace_all(&mut section.rooms, old, new),
                (Rename::Room(old, new), Value::RoomTag(tag)) => replace_all(&mut tag.rooms, old, new),
                (Rename::Room(old, new), Value::Assignment(assignment)) => {
                    if let Some(room) = &mut assignment.room {
                        replace(room, old, new);
                    }
                }
                (Rename::Slot(old, new), Value::Section(section)) => replace_all(&mut section.slots, old, new),
                (Rename::Slot(old, new), Value::SlotTag(tag)) => replace_all(&mut tag.slots, old, new),
                (Rename::Slot(old, new), Value::Assignment(assignment)) => replace(&mut assignment.slot, old, new),
                (Rename::Course(old, new), Value::Section(section)) => replace(&mut section.course, old, new),
                (Rename::Course(old, new), Value::Course(course)) => {
                    replace_all(&mut course.prerequisites, old, new);
                    replace_all(&mut course.corequisites, old, new);
                }
                (Rename::Course(old, new), Value::ConflictGroup(group)) => replace_all(&mut group.courses, old, new),
                (Rename::Course(old, new), Value::AntiConflict(rule)) => replace_all(&mut rule.courses, old, new),
                (Rename::RoomTag(old, new), Value::Section(section)) => replace_all(&mut section.room_tags, old, new),
                (Rename::RoomTag(old, new), Value::RoomTag(tag)) => replace(&mut tag.name, old, new),
                (Rename::SlotTag(old, new), Value::SlotTag(tag)) => replace(&mut tag.name, old, new),
                (Rename::SlotTag(old, new), Value::Section(section)) => replace_all(&mut section.slot_tags, old, new),
                (Rename::Department(old, new), Value::Faculty(item)) => replace(&mut item.department, old, new),
                (Rename::Department(old, new), Value::Course(item)) => replace(&mut item.department, old, new),
                (Rename::Department(old, new), Value::Section(item)) => replace(&mut item.department, old, new),
                (Rename::Department(old, new), Value::Program(item)) => replace(&mut item.department, old, new),
                (Rename::Department(old, new), Value::ConflictGroup(item)) => replace(&mut item.department, old, new),
                (Rename::Program(old, new), Value::ConflictGroup(item)) => replace(&mut item.program, old, new),
                (Rename::Building(old, new), Value::Room(item)) => replace(&mut item.building, old, new),
                (Rename::CourseFormat(old, new), Value::Course(item)) => {
                    if let Some(format) = &mut item.format {
                        replace(format, old, new);
                    }
                }
                _ => {}
            }
        }
        let (key, encoded) = canonical(Record { value: Some(value) })?;
        if rewritten.insert(key.clone(), encoded).is_some() {
            return Err(CommitError::Conflict(vec![key]));
        }
    }
    if let Some(metadata) = records.remove(b"solve_metadata".as_slice()) {
        rewritten.insert(b"solve_metadata".to_vec(), metadata);
    }
    *records = rewritten;
    Ok(())
}

fn rename_preferences(rename: &Rename, list: &mut crate::sync::wire::FacultyPreferenceList) {
    use crate::sync::wire::PreferenceKind;
    if let Rename::Faculty(old, new) = rename {
        replace(&mut list.faculty, old, new);
    }
    for request in &mut list.requests {
        match rename {
            Rename::Faculty(old, new) => {
                if let Some(partner) = &mut request.other_faculty {
                    replace(partner, old, new);
                }
            }
            Rename::Section(old, new) => {
                if let Some(section) = &mut request.section {
                    replace(section, old, new);
                }
                if request.kind == PreferenceKind::UseSameTimePattern as i32 {
                    replace_all(&mut request.targets, old, new);
                }
            }
            Rename::Slot(old, new) => {
                if let Some(slot) = &mut request.slot {
                    replace(slot, old, new);
                }
            }
            Rename::RoomTag(old, new) if request.kind == PreferenceKind::AvoidSectionInRooms as i32 => {
                replace_all(&mut request.targets, old, new);
            }
            Rename::SlotTag(old, new) if request.kind == PreferenceKind::AvoidSectionInTimeSlots as i32 => {
                replace_all(&mut request.targets, old, new);
            }
            _ => {}
        }
    }
}

fn replace(value: &mut String, old: &str, new: &str) {
    if value == old {
        value.clear();
        value.push_str(new);
    }
}

fn replace_all(values: &mut [String], old: &str, new: &str) {
    for value in values {
        replace(value, old, new);
    }
}

fn canonical(mut record: Record) -> Result<(Vec<u8>, Vec<u8>), CommitError> {
    if let Some(Value::ConflictGroup(group)) = record.value.as_mut() {
        if [&group.department, &group.program, &group.name]
            .iter()
            .any(|part| part.trim().is_empty() || part.contains('\0'))
            || group.priority >= 10
            || group.reduction.is_some_and(|value| value > 10)
        {
            return Err(invalid("invalid curriculum conflict group"));
        }
        for members in [&mut group.courses, &mut group.sections, &mut group.includes] {
            members.sort();
            members.dedup();
        }
        let key = format!("conflict_group/{}\0{}\0{}", group.department, group.program, group.name);
        return Ok((key.into_bytes(), record.encode_to_vec()));
    }
    // Canonicalize semantic sets before encoding, independently of the order
    // in which the importer or editor supplied its values.
    let (kind, name) = match record.value.as_mut().ok_or_else(|| invalid("missing record value"))? {
        Value::Term(term) => {
            term.holidays.sort();
            term.holidays.dedup();
            ("term", term.name.as_str())
        }
        Value::Department(item) => ("department", item.name.as_str()),
        Value::Program(item) => ("program", item.name.as_str()),
        Value::Building(item) => ("building", item.name.as_str()),
        Value::CourseFormat(item) => {
            validate_numeric_fields([item.workload_multiplier, item.meeting_time_multiplier])?;
            ("course_format", item.name.as_str())
        }
        Value::Course(course) => {
            validate_numeric_fields([course.minimum_credits, course.maximum_credits])?;
            if matches!((course.minimum_credits, course.maximum_credits), (Some(min), Some(max)) if min > max) {
                return Err(invalid("minimum course credits exceed maximum"));
            }
            for keys in [&mut course.prerequisites, &mut course.corequisites, &mut course.rotations] {
                keys.sort();
                keys.dedup();
            }
            ("course", course.code.as_str())
        }
        Value::Room(room) => ("room", room.name.as_str()),
        Value::Slot(slot) => ("slot", slot.name.as_str()),
        Value::Section(section) => {
            validate_numeric_fields([section.credit_hours, section.workload_factor])?;
            section.room_penalties.clear();
            for set in [
                &mut section.rooms,
                &mut section.slots,
                &mut section.faculty,
                &mut section.room_tags,
                &mut section.slot_tags,
            ] {
                set.sort();
                set.dedup();
            }
            ("section", section.code.as_str())
        }
        Value::RoomTag(tag) => {
            tag.rooms.sort();
            tag.rooms.dedup();
            ("room_tag", tag.name.as_str())
        }
        Value::SlotTag(tag) => {
            tag.slots.sort();
            tag.slots.dedup();
            ("slot_tag", tag.name.as_str())
        }
        Value::Faculty(faculty) => {
            validate_numeric_fields([faculty.minimum_workload_credits, faculty.maximum_workload_credits])?;
            if matches!((faculty.minimum_workload_credits, faculty.maximum_workload_credits), (Some(min), Some(max)) if min > max)
            {
                return Err(invalid("minimum faculty workload exceeds maximum"));
            }
            ("faculty", faculty.name.as_str())
        }
        Value::Availability(availability) => {
            availability.windows.sort_by_key(|window| (window.days, window.start, window.end));
            availability.windows.dedup();
            availability.blocked_slots.sort();
            availability.blocked_slots.dedup();
            ("availability", availability.faculty.as_str())
        }
        Value::Preferences(list) => {
            if list.days > 127 || list.requests.len() > 90 {
                return Err(invalid("invalid faculty preference list"));
            }
            let mut shared_requests = 0;
            for request in &mut list.requests {
                use crate::sync::wire::PreferenceKind as Kind;
                let kind = Kind::try_from(request.kind).map_err(|_| invalid("unknown faculty preference kind"))?;
                let takes_section = matches!(kind, Kind::AvoidSectionInRooms | Kind::AvoidSectionInTimeSlots);
                let takes_targets = takes_section || kind == Kind::UseSameTimePattern;
                let takes_minutes = matches!(
                    kind,
                    Kind::AvoidGapBetweenClassClustersShorterThan
                        | Kind::AvoidGapBetweenClassClustersLongerThan
                        | Kind::AvoidClassClusterShorterThan
                        | Kind::AvoidClassClusterLongerThan
                );
                let takes_partner = kind == Kind::WantSameDayOffAs;
                if kind as i32 == 0
                    || takes_section != request.section.is_some()
                    || (kind == Kind::AvoidTimeSlot) != request.slot.is_some()
                    || takes_partner != request.other_faculty.is_some()
                    || takes_minutes != request.minutes.is_some()
                    || request.minutes.is_some_and(|minutes| !(51..720).contains(&minutes))
                    || (!takes_targets && !request.targets.is_empty())
                {
                    return Err(invalid("invalid faculty preference request payload"));
                }
                shared_requests += usize::from(takes_partner);
                request.effective_priority = None;
                request.targets.sort();
                request.targets.dedup();
            }
            if shared_requests > 1 {
                return Err(invalid("faculty preference list has more than one shared day-off request"));
            }
            ("preferences", list.faculty.as_str())
        }
        Value::Assignment(assignment) => ("assignment", assignment.section.as_str()),
        Value::Placement(_) => ("placement", "placement"),
        Value::ConflictGroup(_) => unreachable!("handled above"),
        Value::SectionConflict(_)
        | Value::Diagnostic(_)
        | Value::PlacementScore(_)
        | Value::SolveMetadata(_)
        | Value::PreferenceReport(_) => {
            return Err(invalid("cannot write prepared records"));
        }
        Value::AntiConflict(rule) => {
            if rule.priority >= 10 {
                return Err(invalid("invalid anti-conflict priority"));
            }
            for keys in [&mut rule.courses, &mut rule.sections] {
                keys.sort();
                keys.dedup();
            }
            ("anti_conflict", rule.section.as_str())
        }
    };
    if name.trim().is_empty() || name.contains('\0') {
        return Err(invalid("empty or invalid natural key"));
    }
    let key = match kind {
        "term" | "placement" => kind.to_owned(),
        _ => format!("{kind}/{name}"),
    };
    Ok((key.into_bytes(), record.encode_to_vec()))
}

fn validate_numeric_fields(values: impl IntoIterator<Item = Option<f64>>) -> Result<(), CommitError> {
    if values.into_iter().flatten().any(|value| !value.is_finite() || value < 0.0) {
        return Err(invalid("numeric scheduling fields must be finite and nonnegative"));
    }
    Ok(())
}

fn decode(bytes: &[u8]) -> Result<Value, CommitError> {
    Record::decode(bytes)
        .ok()
        .and_then(|record| record.value)
        .ok_or_else(|| invalid("invalid stored scheduling record"))
}

fn prepare(records: &Records, changed_assignments: &BTreeSet<&str>) -> Result<Published, CommitError> {
    let mut values = Vec::with_capacity(records.len());
    for (key, bytes) in records {
        if key != b"solve_metadata" {
            values.push((decode(bytes)?, bytes));
        }
    }
    let mut sections = BTreeMap::new();
    let mut slots = BTreeMap::new();
    let mut rooms = BTreeSet::new();
    let mut room_tags = BTreeMap::new();
    let mut slot_tags = BTreeMap::new();
    let mut faculty = BTreeMap::new();
    let mut availability = BTreeMap::new();
    let mut preference_lists = BTreeMap::new();
    for (value, _) in &values {
        match value {
            Value::Section(section) => {
                sections.insert(section.code.as_str(), section.clone());
            }
            Value::Room(room) => {
                rooms.insert(room.name.as_str());
            }
            Value::Slot(slot) => {
                if slot.days == 0
                    || slot.days > 127
                    || slot.duration == 0
                    || slot.start.saturating_add(slot.duration) > 1440
                {
                    return Err(invalid(format!("invalid meeting time {}", slot.name)));
                }
                slots.insert(slot.name.as_str(), slot);
            }
            Value::RoomTag(tag) => {
                room_tags.insert(tag.name.as_str(), &tag.rooms);
            }
            Value::SlotTag(tag) => {
                slot_tags.insert(tag.name.as_str(), &tag.slots);
            }
            Value::Faculty(record) => {
                if record.department.is_empty() {
                    return Err(invalid(format!("missing department for {}", record.name)));
                }
                faculty.insert(record.name.as_str(), record.department.as_str());
            }
            Value::Availability(record) => {
                if record.windows.iter().any(|window| {
                    window.days == 0 || window.days > 127 || window.start >= window.end || window.end > 1440
                }) {
                    return Err(invalid(format!("invalid availability for {}", record.faculty)));
                }
                availability.insert(record.faculty.as_str(), record);
            }
            Value::Preferences(list) => {
                preference_lists.insert(list.faculty.as_str(), list);
            }
            _ => {}
        }
    }

    for members in room_tags.values() {
        if members.iter().any(|name| !rooms.contains(name.as_str())) {
            return Err(invalid("room tag refers to an unknown room"));
        }
    }
    for members in slot_tags.values() {
        if members.iter().any(|name| !slots.contains_key(name.as_str())) {
            return Err(invalid("slot tag refers to an unknown time slot"));
        }
    }
    if availability.keys().any(|name| !faculty.contains_key(name)) {
        return Err(invalid("availability refers to unknown faculty"));
    }
    if availability.values().flat_map(|record| &record.blocked_slots).any(|slot| !slots.contains_key(slot.as_str())) {
        return Err(invalid("availability blocks an unknown time slot"));
    }
    for section in sections.values_mut() {
        // A prepared section carries resolved domains. The editable section
        // retains its selectors so a later tag edit can reprepare every user.
        for name in section.room_tags.drain(..) {
            section.rooms.extend(
                room_tags
                    .get(name.as_str())
                    .ok_or_else(|| invalid(format!("unknown room tag {name}")))?
                    .iter()
                    .cloned(),
            );
        }
        let mut explicit = section.slots.clone();
        for name in section.slot_tags.drain(..) {
            if slots.contains_key(name.as_str()) {
                explicit.push(name.clone());
            }
            section.slots.extend(
                slot_tags
                    .get(name.as_str())
                    .ok_or_else(|| invalid(format!("unknown slot tag {name}")))?
                    .iter()
                    .cloned(),
            );
        }
        section.rooms.sort();
        section.rooms.dedup();
        section.slots.sort();
        section.slots.dedup();
        if section.faculty.iter().any(|name| !faculty.contains_key(name.as_str())) {
            return Err(invalid(format!("unknown faculty assigned to {}", section.code)));
        }
        if section.slots.iter().any(|name| !slots.contains_key(name.as_str())) {
            return Err(invalid(format!("unknown time slot for {}", section.code)));
        }
        section.slots.retain(|name| {
            section.faculty.iter().all(|teacher| {
                let record = availability.get(teacher.as_str());
                let windows = record.map_or(&[][..], |value| value.windows.as_slice());
                let blocked = record.is_some_and(|value| value.blocked_slots.binary_search(name).is_ok());
                !blocked && (explicit.contains(name) || available(slots[name.as_str()], windows))
            })
        });
    }

    // Validate explicit references first. An empty domain is meaningful and
    // is retained for unscheduled activities and incomplete scheduling input.
    for section in sections.values() {
        if section.department.is_empty()
            || section.course.is_empty()
            || section.rooms.iter().any(|room| !rooms.contains(room.as_str()))
            || section.slots.iter().any(|slot| !slots.contains_key(slot.as_str()))
        {
            return Err(invalid(format!("invalid section inputs for {}", section.code)));
        }
    }

    // Registration aliases stay in the editable tree. Only a physical
    // meeting gets a prepared activity and a placement key.
    for section in sections.values() {
        if let Some(primary) = &section.primary_section {
            let owner =
                sections.get(primary.as_str()).ok_or_else(|| invalid(format!("unknown primary section {primary}")))?;
            if primary == &section.code
                || owner.primary_section.is_some()
                || section.supplemental_for.is_some()
                || !section.rooms.is_empty()
                || !section.slots.is_empty()
                || !section.faculty.is_empty()
            {
                return Err(invalid(format!("invalid cross-listing {}", section.code)));
            }
        }
        if let Some(primary) = &section.supplemental_for
            && (primary == &section.code || !sections.contains_key(primary.as_str()) || !section.faculty.is_empty())
        {
            return Err(invalid(format!("invalid supplemental meeting {}", section.code)));
        }
    }

    let conflicts = prepare_conflicts(&values, &sections)?;
    let mut placed: Vec<(&crate::sync::wire::Section, &crate::sync::wire::Slot, Option<&str>)> = Vec::new();
    let mut diagnostics = Vec::new();
    let mut room_penalties = BTreeMap::<String, BTreeMap<String, u32>>::new();
    let mut anti_conflicts = BTreeMap::<(&str, u32), BTreeSet<&str>>::new();
    let mut leaves = Vec::with_capacity(values.len());
    for (value, bytes) in &values {
        let path = match &value {
            Value::Term(_) => vec!["term"],
            Value::Room(room) => vec!["rooms", &room.name],
            Value::Department(item) => vec!["departments", &item.name, "profile"],
            Value::Program(item) => vec!["departments", &item.department, "programs", &item.name, "profile"],
            Value::Building(item) => vec!["buildings", &item.name],
            Value::CourseFormat(item) => vec!["course_formats", &item.name],
            Value::Course(course) => vec!["departments", &course.department, "courses", &course.code, "catalog"],
            Value::Slot(slot) => vec!["slots", &slot.name],
            Value::Placement(_) => vec!["placement_present"],
            Value::ConflictGroup(group) => {
                vec!["departments", &group.department, "programs", &group.program, "conflicts", &group.name]
            }
            Value::AntiConflict(rule) => {
                let source = sections
                    .get(rule.section.as_str())
                    .ok_or_else(|| invalid(format!("unknown anti-conflict section {}", rule.section)))?;
                if rule.sections.iter().any(|key| !sections.contains_key(key.as_str())) {
                    return Err(invalid(format!("unknown anti-conflict target for {}", rule.section)));
                }
                let single = meeting(source, &sections);

                // Resolve aliases after matching the raw course or section
                // selector, and fold duplicate aliases into one target.
                if is_activity(single) {
                    let group = anti_conflicts.entry((&single.code, rule.priority)).or_default();
                    for target in sections.values().filter(|section| {
                        rule.courses.binary_search(&section.course).is_ok()
                            || rule.sections.binary_search(&section.code).is_ok()
                    }) {
                        let target = meeting(target, &sections);
                        if is_activity(target) && target.code != single.code {
                            group.insert(&target.code);
                        }
                    }
                }
                vec![
                    "departments",
                    &source.department,
                    "courses",
                    &source.course,
                    "sections",
                    &source.code,
                    "anti_conflict",
                ]
            }
            Value::SectionConflict(_)
            | Value::Diagnostic(_)
            | Value::PlacementScore(_)
            | Value::SolveMetadata(_)
            | Value::PreferenceReport(_) => {
                return Err(invalid("unexpected stored prepared record"));
            }
            Value::RoomTag(tag) => vec!["room_tags", &tag.name],
            Value::SlotTag(tag) => vec!["slot_tags", &tag.name],
            Value::Section(section) => {
                vec!["departments", &section.department, "courses", &section.course, "sections", &section.code, "input"]
            }
            Value::Faculty(record) => vec!["departments", &record.department, "faculty", &record.name, "profile"],
            Value::Availability(record) => {
                vec!["departments", faculty[record.faculty.as_str()], "faculty", &record.faculty, "availability"]
            }
            Value::Preferences(list) => {
                use crate::sync::wire::PreferenceKind;
                let department = *faculty
                    .get(list.faculty.as_str())
                    .ok_or_else(|| invalid(format!("unknown faculty {}", list.faculty)))?;
                let mut prepared = list.clone();
                for (position, request) in prepared.requests.iter_mut().enumerate() {
                    if request.section.as_deref().is_some_and(|key| !sections.contains_key(key))
                        || request.slot.as_deref().is_some_and(|key| !slots.contains_key(key))
                        || (request.kind == PreferenceKind::UseSameTimePattern as i32
                            && request.targets.iter().any(|key| !sections.contains_key(key.as_str())))
                    {
                        return Err(invalid(format!("unknown preference target for {}", list.faculty)));
                    }
                    if request.kind == PreferenceKind::WantSameDayOffAs as i32 {
                        let partner = request
                            .other_faculty
                            .as_deref()
                            .ok_or_else(|| invalid("missing shared day-off partner"))?;
                        if partner == list.faculty || !faculty.contains_key(partner) {
                            return Err(invalid(format!("invalid shared day-off partner {partner}")));
                        }
                        let reciprocal = preference_lists.get(partner).is_some_and(|peer| {
                            peer.days == list.days
                                && peer.requests.iter().any(|request| {
                                    request.kind == PreferenceKind::WantSameDayOffAs as i32
                                        && request.other_faculty.as_deref() == Some(list.faculty.as_str())
                                })
                        });
                        if !reciprocal {
                            let position = position.to_string();
                            leaves.push(leaf(
                                ["diagnostics", "faculty", &list.faculty, "shared_day_off", &position],
                                Record {
                                    value: Some(Value::Diagnostic(crate::sync::wire::Diagnostic {
                                        section: String::new(),
                                        faculty: Some(list.faculty.clone()),
                                        code: "missing_shared_day_off_counterpart".into(),
                                        detail: format!(
                                            "{} and {partner} need matching reciprocal day-off requests",
                                            list.faculty
                                        ),
                                    })),
                                }
                                .encode_to_vec(),
                            ));
                        }
                    }
                    let tags = match PreferenceKind::try_from(request.kind) {
                        Ok(PreferenceKind::AvoidSectionInRooms) => Some(&room_tags),
                        Ok(PreferenceKind::AvoidSectionInTimeSlots) => Some(&slot_tags),
                        _ => None,
                    };
                    if let Some(tags) = tags {
                        let mut resolved = BTreeSet::new();
                        for key in &request.targets {
                            let members = tags
                                .get(key.as_str())
                                .ok_or_else(|| invalid(format!("unknown preference tag {key}")))?;
                            resolved.extend(members.iter().cloned());
                        }
                        request.targets = resolved.into_iter().collect();
                        if request.kind == PreferenceKind::AvoidSectionInRooms as i32
                            && let Some(section) = &request.section
                        {
                            let penalties = room_penalties.entry(section.clone()).or_default();
                            for room in &request.targets {
                                let priority = 10 + position as u32;
                                penalties
                                    .entry(room.clone())
                                    .and_modify(|p| *p = (*p).min(priority))
                                    .or_insert(priority);
                            }
                        }
                    }
                }
                leaves.push(leaf(
                    ["prepared", "departments", department, "faculty", &list.faculty, "preferences"],
                    Record { value: Some(Value::Preferences(prepared)) }.encode_to_vec(),
                ));
                vec!["departments", department, "faculty", &list.faculty, "preferences"]
            }
            Value::Assignment(assignment) => {
                let changed = changed_assignments.contains(assignment.section.as_str());
                let section = sections.get(assignment.section.as_str());
                let slot = slots.get(assignment.slot.as_str());
                let eligible = section.zip(slot).filter(|(section, _)| {
                    is_activity(section)
                        && section.slots.contains(&assignment.slot)
                        && !assignment.room.as_ref().map_or(section.requires_room, |room| !section.rooms.contains(room))
                });
                if !records.contains_key(b"placement".as_slice()) {
                    return Err(invalid("assignment requires a placement"));
                }
                // Retain the raw record for optimistic repairs, even when
                // the current inputs can no longer support its assignment.
                if let Some((section, slot)) = eligible {
                    let conflict = placed.iter().find(|&&(other, other_slot, other_room)| {
                        overlaps(slot, other_slot)
                            && (assignment.room.as_deref().is_some_and(|room| Some(room) == other_room)
                                || conflicts.get(&ordered_pair(&other.code, &section.code)) == Some(&0))
                    });
                    if let Some(&(other, _, _)) = conflict {
                        let detail = format!("placement conflict for {} and {}", section.code, other.code);
                        if changed || changed_assignments.contains(other.code.as_str()) {
                            return Err(invalid(detail));
                        }
                        diagnostics.push((assignment.section.as_str(), "placement_conflict", detail));
                    } else {
                        placed.push((section, *slot, assignment.room.as_deref()));
                    }
                } else {
                    let detail = format!("invalid assignment for {}", assignment.section);
                    if changed {
                        return Err(invalid(detail));
                    }
                    diagnostics.push((assignment.section.as_str(), "invalid_assignment", detail));
                }
                let Some(section) = section else {
                    leaves.push(leaf(["obsolete_assignments", &assignment.section], (*bytes).clone()));
                    continue;
                };
                vec![
                    "departments",
                    &section.department,
                    "courses",
                    &section.course,
                    "sections",
                    &section.code,
                    "placement",
                ]
            }
        };
        leaves.push(Leaf {
            path: Some(Path { keys: path.into_iter().map(|part| part.as_bytes().to_vec()).collect() }),
            value: (*bytes).clone(),
        });
    }
    for section in sections.values().filter(|section| is_activity(section)) {
        if section.slots.is_empty() {
            diagnostics.push((&section.code, "empty_time_domain", format!("{} has no eligible times", section.code)));
        }
        if section.requires_room && section.rooms.is_empty() {
            diagnostics.push((&section.code, "empty_room_domain", format!("{} has no eligible rooms", section.code)));
        }
        let path =
            ["prepared", "departments", &section.department, "courses", &section.course, "sections", &section.code];
        let mut prepared = section.clone();
        if let Some(penalties) = room_penalties.remove(&section.code) {
            prepared.room_penalties = penalties
                .into_iter()
                .filter(|(room, _)| section.rooms.binary_search(room).is_ok())
                .map(|(room, priority)| crate::sync::wire::RoomPenalty { room, priority })
                .collect();
        }
        leaves.push(Leaf {
            path: Some(Path { keys: path.into_iter().map(|key| key.as_bytes().to_vec()).collect() }),
            value: Record { value: Some(Value::Section(prepared)) }.encode_to_vec(),
        });
    }
    for ((first, second), priority) in conflicts {
        let a = &sections[first];
        let b = &sections[second];
        let mut path = vec!["prepared"];
        if a.department == b.department {
            path.extend(["departments", &a.department]);
        }
        path.extend(["conflicts", first, second]);
        leaves.push(Leaf {
            path: Some(Path { keys: path.into_iter().map(|key| key.as_bytes().to_vec()).collect() }),
            value: Record {
                value: Some(Value::SectionConflict(crate::sync::wire::SectionConflict {
                    first: first.into(),
                    second: second.into(),
                    priority,
                })),
            }
            .encode_to_vec(),
        });
    }
    let placed_slots: BTreeMap<_, _> =
        placed.iter().map(|(section, slot, _)| (section.code.as_str(), slot.name.as_str())).collect();
    for ((single, priority), group) in anti_conflicts {
        if priority == 0
            && let Some(slot) = placed_slots.get(single)
        {
            let targets: Vec<_> = group.iter().filter_map(|target| placed_slots.get(target)).collect();
            if !targets.is_empty() && !targets.contains(&slot) {
                let detail = format!("hard anti-conflict violated for {single}");
                if changed_assignments.contains(single)
                    || group.iter().any(|target| changed_assignments.contains(target))
                {
                    return Err(invalid(detail));
                }
                diagnostics.push((single, "hard_anti_conflict", detail));
            }
        }
        if group.is_empty() {
            continue;
        }
        let source = &sections[single];
        let mut path = vec!["prepared"];
        if group.iter().all(|target| sections[target].department == source.department) {
            path.extend(["departments", &source.department]);
        }
        let priority_key = priority.to_string();
        path.extend(["anti_conflicts", single, &priority_key]);
        leaves.push(Leaf {
            path: Some(Path { keys: path.into_iter().map(|key| key.as_bytes().to_vec()).collect() }),
            value: Record {
                value: Some(Value::AntiConflict(crate::sync::wire::AntiConflict {
                    section: single.into(),
                    priority,
                    courses: vec![],
                    sections: group.into_iter().map(str::to_owned).collect(),
                })),
            }
            .encode_to_vec(),
        });
    }
    for (section, code, detail) in diagnostics {
        leaves.push(leaf(
            ["diagnostics", section, code],
            Record {
                value: Some(Value::Diagnostic(crate::sync::wire::Diagnostic {
                    section: section.into(),
                    faculty: None,
                    code: code.into(),
                    detail,
                })),
            }
            .encode_to_vec(),
        ));
    }
    if values_have_preferences(&leaves) {
        balance_preferences(&mut leaves)?;
    }
    if records.contains_key(b"placement".as_slice()) {
        add_placement_score(&mut leaves)?;
        if let Some(encoded) = records.get(b"solve_metadata".as_slice()) {
            let Value::SolveMetadata(mut metadata) = decode(encoded)? else {
                return Err(invalid("invalid placement metadata"));
            };
            let snapshot = crate::sync::wire::Snapshot { root: None, leaves };
            validate_solve_metadata(&snapshot, &values, &mut metadata)?;
            leaves = snapshot.leaves;
            leaves.push(leaf(
                ["prepared", "solve_metadata"],
                Record { value: Some(Value::SolveMetadata(metadata)) }.encode_to_vec(),
            ));
        }
    }
    Published::new(leaves).map_err(invalid)
}

fn validate_solve_metadata(
    snapshot: &crate::sync::wire::Snapshot,
    values: &[(Value, &Vec<u8>)],
    metadata: &mut crate::sync::wire::SolveMetadata,
) -> Result<(), CommitError> {
    use crate::solve_metadata::{assignment_hash, objective_hash};

    if !metadata.optimum_score_prefix.is_empty() {
        let score = snapshot.leaves.last().ok_or_else(|| invalid("missing placement score"))?;
        let Value::PlacementScore(score) = decode(&score.value)? else {
            return Err(invalid("missing placement score"));
        };
        let assignments = values
            .iter()
            .filter_map(|(value, _)| if let Value::Assignment(assignment) = value { Some(assignment) } else { None });
        if !score.unplaced.is_empty()
            || !score.levels.starts_with(&metadata.optimum_score_prefix)
            || objective_hash(snapshot).is_none_or(|root| root.hash != metadata.objective_hash)
            || assignment_hash(assignments) != metadata.assignment_hash
        {
            metadata.optimum_score_prefix.clear();
        }
    }
    if metadata.optimum_score_prefix.is_empty() {
        metadata.objective_hash.clear();
        metadata.assignment_hash.clear();
    }
    Ok(())
}

fn published_score(published: &Published) -> Result<Vec<i32>, CommitError> {
    for leaf in &published.snapshot().leaves {
        if leaf.path.as_ref().is_some_and(|path| path.keys == [b"prepared".as_slice(), b"placement_score".as_slice()])
            && let Value::PlacementScore(score) = decode(&leaf.value)?
        {
            return Ok(score.levels);
        }
    }
    Err(invalid("missing placement score"))
}

fn add_placement_score(leaves: &mut Vec<Leaf>) -> Result<(), CommitError> {
    use crate::sync::wire::{PlacementScore, Snapshot};

    // Evaluate the same projected placement the solver sees. Raw invalid
    // assignments remain in their own leaves for before-value comparison.
    let snapshot = Snapshot { root: None, leaves: leaves.clone() };
    let source = crate::prepared_input::SolverSnapshot::decode(snapshot)
        .map_err(|error| invalid(format!("preparing placement score: {error}")))?;
    debug_assert!(source.placement_exists);
    let schedule = source.schedule().map_err(|error| invalid(format!("scoring placement: {error}")))?;
    let unplaced = source
        .input
        .sections
        .iter()
        .zip(&schedule.placements)
        .filter(|(_, placement)| placement.time_slot.is_none())
        .map(|(section, _)| section.name.clone())
        .collect();
    leaves.push(leaf(
        ["prepared", "placement_score"],
        Record {
            value: Some(Value::PlacementScore(PlacementScore {
                levels: schedule.score.levels.into_iter().map(i32::from).collect(),
                unplaced,
            })),
        }
        .encode_to_vec(),
    ));
    Ok(())
}

fn values_have_preferences(leaves: &[Leaf]) -> bool {
    leaves.iter().any(is_prepared_preferences)
}

fn is_prepared_preferences(leaf: &Leaf) -> bool {
    leaf.path.as_ref().is_some_and(|path| {
        let keys: Vec<_> = path.keys.iter().map(Vec::as_slice).collect();
        matches!(keys.as_slice(), [b"prepared", b"departments", _, b"faculty", _, b"preferences"])
    })
}

fn balance_preferences(leaves: &mut Vec<Leaf>) -> Result<(), CommitError> {
    use crate::score::Criterion;
    use crate::sync::wire::Snapshot;

    // The transient compact input uses the same solver conversion as
    // clients. Export ranks by faculty name and existing request position.
    let snapshot = Snapshot { root: None, leaves: leaves.to_vec() };
    let prepared = crate::prepared_input::SolverSnapshot::for_rebucketing(snapshot)
        .map_err(|error| invalid(format!("preparing faculty preferences: {error}")))?;
    if let Some(text) = prepared.preference_report {
        leaves.push(leaf(
            ["prepared", "preference_report"],
            Record { value: Some(Value::PreferenceReport(crate::sync::wire::PreferenceReport { text })) }
                .encode_to_vec(),
        ));
    }
    let input = prepared.input;
    for index in prepared.deferred_preferences {
        let faculty = &input.faculty[index].name;
        leaves.push(leaf(
            ["diagnostics", "faculty", faculty, "preference_balancing"],
            Record {
                value: Some(Value::Diagnostic(crate::sync::wire::Diagnostic {
                    faculty: Some(faculty.clone()),
                    section: String::new(),
                    code: "preference_balancing_deferred".into(),
                    detail: "Preference balancing requires a feasible local timetable".into(),
                })),
            }
            .encode_to_vec(),
        ));
    }
    let ranks: BTreeMap<_, _> = input
        .criteria
        .iter()
        .filter_map(|criterion| {
            let Criterion::OwnedFacultyPreference(preference) = criterion else { return None };
            Some(((input.faculty[preference.faculty].name.as_str(), preference.stated_priority), preference.priority))
        })
        .collect();
    for leaf in leaves.iter_mut().filter(|leaf| is_prepared_preferences(leaf)) {
        let Value::Preferences(mut list) = decode(&leaf.value)? else { continue };
        for (position, request) in list.requests.iter_mut().enumerate() {
            request.effective_priority =
                ranks.get(&(list.faculty.as_str(), 10 + position as u8)).copied().map(u32::from);
        }
        leaf.value = Record { value: Some(Value::Preferences(list)) }.encode_to_vec();
    }
    Ok(())
}

fn leaf<'a>(path: impl IntoIterator<Item = &'a str>, value: Vec<u8>) -> Leaf {
    Leaf { path: Some(Path { keys: path.into_iter().map(|part| part.as_bytes().to_vec()).collect() }), value }
}

fn overlaps(a: &crate::sync::wire::Slot, b: &crate::sync::wire::Slot) -> bool {
    a.days & b.days != 0 && a.start < b.start + b.duration && b.start < a.start + a.duration
}

fn available(slot: &crate::sync::wire::Slot, windows: &[crate::sync::wire::AvailabilityWindow]) -> bool {
    // Each meeting day needs coverage. Adjacent windows can jointly cover
    // a meeting, so accumulate their usable intervals until coverage stops.
    (0..7).filter(|day| slot.days & (1 << day) != 0).all(|day| {
        let mut covered = slot.start;
        loop {
            let next = windows
                .iter()
                .filter(|window| window.days & (1 << day) != 0 && window.start <= covered)
                .map(|window| window.end)
                .max()
                .unwrap_or(covered);
            if next >= slot.start + slot.duration {
                return true;
            }
            if next <= covered {
                return false;
            }
            covered = next;
        }
    })
}

type SectionPair<'a> = (&'a str, &'a str);
type GroupKey<'a> = (&'a str, &'a str, &'a str);

fn prepare_conflicts<'a>(
    values: &'a [(Value, &Vec<u8>)],
    sections: &'a BTreeMap<&str, crate::sync::wire::Section>,
) -> Result<BTreeMap<SectionPair<'a>, u32>, CommitError> {
    use crate::sync::wire::ConflictGroup;

    let groups: BTreeMap<GroupKey<'_>, &ConflictGroup> = values
        .iter()
        .filter_map(|(value, _)| {
            let Value::ConflictGroup(group) = value else { return None };
            Some(((group.department.as_str(), group.program.as_str(), group.name.as_str()), group))
        })
        .collect();
    let mut per_program = BTreeMap::<_, (Option<u32>, u32)>::new();
    for group in groups.values() {
        let mut courses = BTreeSet::new();
        let mut explicit = BTreeSet::new();
        let mut visited = BTreeSet::new();
        let mut pending = vec![*group];

        // Includes contribute membership only. The outer group's own
        // action and priority apply to every imported member.
        while let Some(member) = pending.pop() {
            if !visited.insert(member.name.as_str()) {
                continue;
            }
            courses.extend(member.courses.iter().map(String::as_str));
            explicit.extend(member.sections.iter().map(String::as_str));
            for name in &member.includes {
                pending.push(
                    *groups
                        .get(&(group.department.as_str(), group.program.as_str(), name.as_str()))
                        .ok_or_else(|| invalid(format!("unknown conflict include {name} in {}", member.name)))?,
                );
            }
        }
        if explicit.iter().any(|section| !sections.contains_key(section)) {
            return Err(invalid(format!("unknown section in conflict group {}", group.name)));
        }
        let members: Vec<_> = sections
            .values()
            .filter(|section| explicit.contains(section.code.as_str()) || courses.contains(section.course.as_str()))
            .collect();
        for (i, first) in members.iter().enumerate() {
            for second in &members[i + 1..] {
                // Course-only membership does not create a conflict
                // between alternate offerings of that same course.
                if first.course == second.course
                    && !explicit.contains(first.code.as_str())
                    && !explicit.contains(second.code.as_str())
                {
                    continue;
                }
                let (boost, reduction) = per_program
                    .entry((&group.department, &group.program, first.code.as_str(), second.code.as_str()))
                    .or_default();
                if let Some(priority) = group.reduction {
                    *reduction = (*reduction).max(priority);
                } else {
                    *boost = Some(boost.map_or(group.priority, |priority| priority.min(group.priority)));
                }
            }
        }
    }

    // Reduce within the owning program first. Another program may still
    // require the pair, and a hard conflict always survives reductions.
    let courses: BTreeMap<_, _> = values
        .iter()
        .filter_map(|(value, _)| {
            let Value::Course(course) = value else { return None };
            Some((course.code.as_str(), course))
        })
        .collect();

    // Count student choices by original course, even for unscheduled
    // sections. An alias of the same meeting adds no separate choice.
    let mut choices = BTreeMap::<_, BTreeSet<_>>::new();
    for section in sections.values().filter(|section| section.supplemental_for.is_none()) {
        choices
            .entry(section.course.as_str())
            .or_default()
            .insert(section.primary_section.as_deref().unwrap_or(&section.code));
    }
    let choice_count = |code: &str| {
        courses
            .get(code)
            .and_then(|course| course.section_count_override)
            .map_or_else(|| choices.get(code).map_or(0, BTreeSet::len), |count| count as usize)
    };

    // Traverse prerequisite and corequisite links together, then retain
    // only indirect relationships or direct prerequisites as exclusions.
    let mut prerequisites = BTreeSet::new();
    for (&code, course) in &courses {
        let mut visited = BTreeSet::new();
        let mut pending: Vec<_> = course.prerequisites.iter().chain(&course.corequisites).map(String::as_str).collect();
        while let Some(key) = pending.pop() {
            if !visited.insert(key) {
                continue;
            }
            let next = courses.get(key).ok_or_else(|| invalid(format!("unknown required course {key}")))?;
            pending.extend(next.prerequisites.iter().chain(&next.corequisites).map(String::as_str));
        }
        for key in visited {
            if course.corequisites.binary_search_by(|item| item.as_str().cmp(key)).is_err() {
                prerequisites.insert(ordered_pair(code, key));
            }
        }
    }

    let mut merged = BTreeMap::<_, u32>::new();
    for ((_, _, first, second), (boost, reduction)) in per_program {
        let Some(boost) = boost else { continue };
        let mut priority = if boost == 0 { 0 } else { boost.max(reduction) };
        let first_course = sections[first].course.as_str();
        let second_course = sections[second].course.as_str();
        if prerequisites.contains(&ordered_pair(first_course, second_course)) {
            continue;
        }
        if priority != 0 && first_course != second_course {
            let alternatives =
                choice_count(first_course).saturating_sub(1) + choice_count(second_course).saturating_sub(1);
            priority += 5 * alternatives.min(2) as u32;
        }
        if priority < 10 {
            let a = meeting(&sections[first], sections);
            let b = meeting(&sections[second], sections);
            if is_activity(a) && is_activity(b) && a.code != b.code {
                let pair = ordered_pair(&a.code, &b.code);
                merged.entry(pair).and_modify(|old| *old = (*old).min(priority)).or_insert(priority);
            }
        }
    }
    for section in sections.values().filter(|section| is_activity(section)) {
        if let Some(primary) = &section.supplemental_for {
            let primary = meeting(&sections[primary.as_str()], sections);
            if is_activity(primary) {
                merged.insert(ordered_pair(&section.code, &primary.code), 0);
            }
        }
    }
    // Faculty overlaps dominate any softer curriculum rule for the
    // same physical pair and belong in the shared prepared contract.
    let mut taught = BTreeMap::<_, Vec<_>>::new();
    for section in sections.values().filter(|section| is_activity(section)) {
        for faculty in &section.faculty {
            taught.entry(faculty.as_str()).or_default().push(section.code.as_str());
        }
    }
    for schedule in taught.values() {
        for (index, first) in schedule.iter().enumerate() {
            for second in &schedule[index + 1..] {
                merged.insert(ordered_pair(first, second), 0);
            }
        }
    }
    Ok(merged)
}

fn is_activity(section: &crate::sync::wire::Section) -> bool {
    section.primary_section.is_none() && !section.unscheduled
}

fn meeting<'a>(
    section: &'a crate::sync::wire::Section,
    sections: &'a BTreeMap<&str, crate::sync::wire::Section>,
) -> &'a crate::sync::wire::Section {
    section.primary_section.as_deref().map_or(section, |key| &sections[key])
}

fn ordered_pair<'a>(a: &'a str, b: &'a str) -> SectionPair<'a> {
    if a < b { (a, b) } else { (b, a) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::wire::{ConflictGroup, Course, Section};

    #[test]
    fn course_and_slot_renames_move_composite_and_explicit_tag_keys() {
        use crate::sync::wire::{Assignment, SlotTag};
        let values = [
            Value::Section(Section {
                code: "CS 1010-01".into(),
                course: "CS 1010".into(),
                slot_tags: vec!["M0900".into()],
                ..Default::default()
            }),
            Value::Assignment(Assignment { section: "CS 1010-01".into(), slot: "M0900".into(), room: None }),
            Value::SlotTag(SlotTag { name: "M0900".into(), slots: vec!["M0900".into()] }),
        ];
        let mut records = values.into_iter().map(|value| canonical(Record { value: Some(value) }).unwrap()).collect();
        cascade(
            &mut records,
            &[Rename::Course("CS 1010".into(), "CS 1020".into()), Rename::Slot("M0900".into(), "M1000".into())],
        )
        .unwrap();
        assert!(!records.contains_key(b"assignment/CS 1010-01".as_slice()));
        assert!(!records.contains_key(b"slot_tag/M0900".as_slice()));
        assert!(matches!(decode(&records[b"assignment/CS 1020-01".as_slice()]).unwrap(),
            Value::Assignment(assignment) if assignment.slot == "M1000"));
        assert!(matches!(decode(&records[b"section/CS 1020-01".as_slice()]).unwrap(),
            Value::Section(section) if section.course == "CS 1020" && section.slot_tags == ["M1000"]));

        let (key, value) = canonical(Record {
            value: Some(Value::Section(Section {
                code: "CS 1030-01".into(),
                course: "CS 1030".into(),
                ..Default::default()
            })),
        })
        .unwrap();
        records.insert(key, value);
        let before = records.clone();
        assert!(matches!(
            cascade(&mut records, &[Rename::Course("CS 1020".into(), "CS 1030".into())]),
            Err(CommitError::Conflict(_))
        ));
        assert_eq!(before, records);
    }

    #[test]
    fn blocked_slot_overrides_explicit_time_without_removing_overlapping_options() {
        use crate::sync::wire::{Faculty, FacultyAvailability, Slot};
        let values = [
            Value::Faculty(Faculty { name: "Ada".into(), department: "Computing".into(), ..Default::default() }),
            Value::Availability(FacultyAvailability {
                faculty: "Ada".into(),
                blocked_slots: vec!["M0900".into()],
                ..Default::default()
            }),
            Value::Slot(Slot { name: "M0900".into(), days: 1, start: 540, duration: 50 }),
            Value::Slot(Slot { name: "M0930".into(), days: 1, start: 570, duration: 50 }),
            Value::Section(Section {
                code: "CS 1010-01".into(),
                course: "CS 1010".into(),
                department: "Computing".into(),
                faculty: vec!["Ada".into()],
                slots: vec!["M0900".into(), "M0930".into()],
                ..Default::default()
            }),
        ];
        let records = values.into_iter().map(|value| canonical(Record { value: Some(value) }).unwrap()).collect();
        let published = prepare(&records, &BTreeSet::new()).unwrap();
        let prepared = published
            .snapshot()
            .leaves
            .iter()
            .find_map(|leaf| {
                if !leaf.path.as_ref()?.keys.first().is_some_and(|key| key == b"prepared") {
                    return None;
                }
                match decode(&leaf.value).unwrap() {
                    Value::Section(section) => Some(section),
                    _ => None,
                }
            })
            .unwrap();
        assert_eq!(prepared.slots, ["M0930"]);
    }

    #[test]
    fn infeasible_local_timetable_defers_preferences_and_preserves_inputs() {
        use crate::sync::wire::{Faculty, FacultyPreference, FacultyPreferenceList, PreferenceKind, Slot, Term};
        let mut values = vec![
            Value::Term(Term { name: "Fall 2027".into(), ..Default::default() }),
            Value::Faculty(Faculty { name: "Ada".into(), department: "Computing".into(), ..Default::default() }),
            Value::Slot(Slot { name: "M0900".into(), days: 1, start: 540, duration: 50 }),
            Value::Preferences(FacultyPreferenceList {
                faculty: "Ada".into(),
                days: 3,
                requests: vec![FacultyPreference { kind: PreferenceKind::WantADayOff as i32, ..Default::default() }],
            }),
        ];
        for code in ["CS 1010-01", "CS 1010-02"] {
            values.push(Value::Section(Section {
                code: code.into(),
                department: "Computing".into(),
                course: "CS 1010".into(),
                slots: vec!["M0900".into()],
                faculty: vec!["Ada".into()],
                ..Default::default()
            }));
        }
        let records = values.into_iter().map(|value| canonical(Record { value: Some(value) }).unwrap()).collect();
        let snapshot = prepare(&records, &BTreeSet::new()).unwrap();
        assert!(snapshot.snapshot().leaves.iter().any(|leaf| matches!(
            decode(&leaf.value).unwrap(),
            Value::Diagnostic(issue) if issue.code == "preference_balancing_deferred" && issue.faculty.as_deref() == Some("Ada")
        )));
        assert!(records.contains_key(b"preferences/Ada".as_slice()));
    }

    #[test]
    fn restart_rebuilds_absent_and_partial_placements_and_retains_receipts() {
        use crate::sync::wire::{Assignment, Change, Placement, Section, Slot, Term};

        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("term.db");
        let (service, _) = SchedulingService::open(&database).unwrap();
        let submit = |operation: &[u8], values: Vec<Value>| CommitRequest {
            solve_metadata: None,
            score_review: None,
            term: "Fall 2027".into(),
            operation_id: operation.to_vec(),
            changes: values
                .into_iter()
                .map(|value| Change { before: None, after: Some(Record { value: Some(value) }), rename: false })
                .collect(),
        };
        let mut seed = vec![
            Value::Term(Term { name: "Fall 2027".into(), ..Term::default() }),
            Value::Slot(Slot { name: "M0900".into(), days: 1, start: 540, duration: 50 }),
        ];
        for code in ["CS 1010-01", "CS 1010-02"] {
            seed.push(Value::Section(Section {
                code: code.into(),
                course: "CS 1010".into(),
                department: "Computing".into(),
                slots: vec!["M0900".into()],
                ..Section::default()
            }));
        }
        let seed_root = service.commit_request(submit(b"seed", seed)).unwrap();
        drop(service);
        let (service, _) = SchedulingService::open(&database).unwrap();
        assert_eq!(service.publisher.borrow().root(), seed_root);
        assert!(
            !service
                .publisher
                .borrow()
                .snapshot()
                .leaves
                .iter()
                .any(|leaf| { matches!(decode(&leaf.value).unwrap(), Value::Placement(_) | Value::PlacementScore(_)) })
        );
        let first = submit(
            b"solve",
            vec![
                Value::Placement(Placement {}),
                Value::Assignment(Assignment { section: "CS 1010-01".into(), slot: "M0900".into(), room: None }),
            ],
        );
        let root = service.commit_request(first.clone()).unwrap();
        drop(service);
        let (service, _) = SchedulingService::open(&database).unwrap();
        assert_eq!(service.publisher.borrow().root(), root);
        assert_eq!(service.commit_request(first).unwrap(), root);
        let published = service.publisher.borrow();
        let score = published
            .snapshot()
            .leaves
            .iter()
            .find_map(|leaf| match decode(&leaf.value).unwrap() {
                Value::PlacementScore(score) => Some(score),
                _ => None,
            })
            .unwrap();
        assert_eq!(score.levels[0], 1);
        assert_eq!(score.unplaced, ["CS 1010-02"]);
    }

    #[test]
    fn audit_captures_both_snapshots_before_repairing_publication() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("term.db");
        let (service, _) = SchedulingService::open(&path).unwrap();
        let root = service
            .commit_request(CommitRequest {
                solve_metadata: None,
                score_review: None,
                operation_id: b"seed".to_vec(),
                term: "Fall 2027".into(),
                changes: vec![crate::sync::wire::Change {
                    rename: false,
                    before: None,
                    after: Some(Record {
                        value: Some(Value::Term(crate::sync::wire::Term {
                            name: "Fall 2027".into(),
                            ..Default::default()
                        })),
                    }),
                }],
            })
            .unwrap();
        let audit_directory = directory.path().join("audit");
        assert!(!service.audit(&audit_directory).unwrap());
        assert!(!audit_directory.exists());
        let stale = Published::new(vec![]).unwrap();
        let stale_root = stale.root();
        service.publisher.send_replace(Arc::new(stale));
        assert!(service.audit(&audit_directory).unwrap());
        assert_eq!(service.publisher.borrow().root(), root);
        let entry = std::fs::read_dir(audit_directory).unwrap().next().unwrap().unwrap();
        let data = std::fs::read(entry.path()).unwrap();
        let artifact = crate::sync::wire::SnapshotAudit::decode(data.as_slice()).unwrap();
        assert_eq!(artifact.format_version, 1);
        assert_eq!(artifact.published.unwrap().root, Some(stale_root));
        assert_eq!(artifact.rebuilt.unwrap().root, Some(root));
    }

    #[test]
    fn curriculum_reduces_before_discounting_and_omits_prerequisite_pairs() {
        let sections = BTreeMap::from([
            ("A-01", Section { code: "A-01".into(), course: "A".into(), ..Section::default() }),
            ("A-90", Section { code: "A-90".into(), course: "A".into(), unscheduled: true, ..Section::default() }),
            ("B-01", Section { code: "B-01".into(), course: "B".into(), ..Section::default() }),
            ("C-01", Section { code: "C-01".into(), course: "C".into(), ..Section::default() }),
            ("C-02", Section { code: "C-02".into(), course: "C".into(), ..Section::default() }),
        ]);
        let group = |name: &str, courses: &[&str], priority, reduction, includes: &[&str]| {
            Value::ConflictGroup(ConflictGroup {
                department: "Computing".into(),
                program: "CS".into(),
                name: name.into(),
                priority,
                reduction,
                courses: courses.iter().map(|name| (*name).into()).collect(),
                includes: includes.iter().map(|name| (*name).into()).collect(),
                ..ConflictGroup::default()
            })
        };
        let empty = Vec::new();
        let values = [
            group("boost", &["A", "B", "C"], 1, None, &[]),
            group("reduce", &[], 0, Some(2), &["boost"]),
            Value::Course(Course { code: "A".into(), prerequisites: vec!["C".into()], ..Course::default() }),
            Value::Course(Course { code: "C".into(), ..Course::default() }),
        ]
        .map(|value| (value, &empty));
        assert_eq!(
            prepare_conflicts(&values, &sections).unwrap(),
            BTreeMap::from([(("A-01", "B-01"), 7), (("B-01", "C-01"), 7), (("B-01", "C-02"), 7),])
        );
    }
}
