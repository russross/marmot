//! Pure scheduling transaction evaluation shared by server and browser.
use crate::authorization::{Action, GrantBook, record_key};
use crate::input::{Input, SectionBlock};
use crate::prepared_input::SolverSnapshot;
use crate::published::Published;
use crate::relationships::ListingSelectors;
use crate::solver::{Schedule, move_section};
use crate::wire::record::Value;
use crate::wire::{
    AuthorizationState, CommitRequest, ConflictGroup, Leaf, Meeting, Path, PreferenceKind, PreparedJoin,
    PreparedMeeting, ProposedPlacement, Record, ScoreReview, SectionConflict, Snapshot, SolveMetadata,
};
use prost::Message;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

mod eligibility;
pub(crate) mod meetings;
#[cfg(test)]
mod projection_tests;
use meetings::Meetings;
mod write_authority;
pub(crate) use write_authority::CommitAuthority;
use write_authority::PlacementChanges;

pub type Records = BTreeMap<Vec<u8>, Vec<u8>>;

pub(crate) fn shared_participants(records: &Records) -> Result<BTreeMap<String, Vec<String>>, CommitError> {
    let mut members = BTreeMap::<String, Vec<String>>::new();
    for (key, value) in records {
        if key.starts_with(b"section_meeting/")
            && let Value::SectionMeeting(link) = decode(value)?
            && link.code != link.meeting
        {
            members.entry(link.meeting).or_default().push(link.code);
        }
    }
    Ok(members)
}

pub struct Change {
    pub key: Vec<u8>,
    pub before: Option<Vec<u8>>,
    pub after: Option<Vec<u8>>,
}

#[derive(Debug)]
pub enum CommitError {
    Unauthenticated,
    Forbidden,
    ActionDenied {
        action: Action,
        resource: String,
    },
    ProtectedScore {
        priority: usize,
        before: i32,
        after: i32,
    },
    PersonalScore(String),
    CredentialFailure,
    Conflict(Vec<Vec<u8>>),
    Invalid(String),
    ScoreReview(String),
    #[cfg(feature = "server")]
    Storage(sqlite::Error),
}

#[cfg(feature = "server")]
impl From<sqlite::Error> for CommitError {
    fn from(error: sqlite::Error) -> Self {
        Self::Storage(error)
    }
}

pub(crate) fn invalid(message: impl Into<String>) -> CommitError {
    CommitError::Invalid(message.into())
}

fn key_text(key: &[u8]) -> Result<&str, CommitError> {
    std::str::from_utf8(key).map_err(|_| invalid("invalid record key"))
}

pub(crate) fn apply_changes(base: &Records, changes: &[Change]) -> Result<Records, CommitError> {
    let conflicts: Vec<_> = changes
        .iter()
        .filter(|change| base.get(&change.key) != change.before.as_ref())
        .map(|change| change.key.clone())
        .collect();
    if !conflicts.is_empty() {
        return Err(CommitError::Conflict(conflicts));
    }
    let mut state = base.clone();
    for change in changes {
        if let Some(after) = &change.after {
            state.insert(change.key.clone(), after.clone());
        } else {
            state.remove(&change.key);
        }
    }
    Ok(state)
}

pub(crate) struct EvaluatedTransaction {
    #[cfg(feature = "server")]
    pub published: Published,
    #[cfg(feature = "server")]
    pub renames: Vec<(String, String)>,
    pub review: Option<ScoreReview>,
}

/// Project a draft for reporting. This does not decide edit authority.
pub fn project_draft(snapshot: &Snapshot, draft: &CommitRequest) -> Result<Snapshot, CommitError> {
    let (base, _) = snapshot_records(snapshot)?;
    let transaction = SchedulingTransaction::parse(resolve_meeting_ids(draft, &base)?.as_ref())?;
    let mut records = apply_changes(&base, &transaction.changes)?;
    materialize_join_members(&base, &mut records)?;
    cascade(&mut records, &transaction.renames)?;
    Ok(prepare(&records, &BTreeSet::new())?.snapshot().clone())
}

/// Build the same projected state for inspection, destination trials and single moves.
pub fn placement_state(
    mut snapshot: Snapshot,
    draft: Option<&CommitRequest>,
) -> Result<(Input, Schedule), CommitError> {
    if let Some(draft) = draft {
        snapshot = project_draft(&snapshot, draft)?;
    }
    let source = SolverSnapshot::decode(snapshot).map_err(|error| invalid(error.to_string()))?;
    let schedule = source.schedule().map_err(|error| invalid(error.to_string()))?;
    Ok((source.input, schedule))
}

/// Suggest the exact writes for a single move on the prospective placement.
pub fn propose_move(
    snapshot: Snapshot,
    draft: Option<&CommitRequest>,
    destination: ProposedPlacement,
    paired_slot: Option<&str>,
) -> Result<Vec<ProposedPlacement>, CommitError> {
    if draft.is_some_and(|request| request.changes.iter().any(|edit| edit.rename)) {
        return Err(invalid("review explicit placement edits when the draft renames records"));
    }
    let (input, mut schedule) = placement_state(snapshot, draft)?;
    let section = input
        .sections
        .iter()
        .position(|section| section.name == destination.section)
        .ok_or_else(|| invalid("unknown scheduling activity"))?;
    let Some(slot) = destination.slot.as_deref() else {
        if destination.room.is_some() {
            return Err(invalid("an unplaced activity cannot specify a room"));
        }
        let mut edits = vec![destination];
        if let Some(p) = input.partner(section) {
            edits.push(ProposedPlacement { section: input.sections[p.other].name.clone(), slot: None, room: None });
        }
        return Ok(edits);
    };
    let options = &input.sections[section];
    let time = options
        .time_slots
        .iter()
        .map(|option| option.time_slot)
        .find(|&index| input.time_slots[index].name == slot)
        .ok_or_else(|| invalid("time slot is outside the activity's prepared domain"))?;
    let room = match destination.room.as_deref() {
        Some(room) => Some(
            options
                .rooms
                .iter()
                .map(|option| option.room)
                .find(|&index| input.rooms[index].name == room)
                .ok_or_else(|| invalid("room is outside the activity's prepared domain"))?,
        ),
        None => None,
    };
    let placed: Vec<_> = schedule.placements.iter().map(|placement| placement.time_slot.is_some()).collect();
    let choice = input
        .choices(section)
        .find(|choice| {
            choice.slot == time
                && paired_slot.is_none_or(|name| choice.paired.is_some_and(|slot| input.time_slots[slot].name == name))
        })
        .ok_or_else(|| invalid("missing compatible choice"))?;
    move_section(&input, &mut schedule, section, choice, &room);
    let mut edits = vec![destination];
    if let Some(p) = input.partner(section) {
        edits.push(ProposedPlacement {
            section: input.sections[p.other].name.clone(),
            slot: Some(input.time_slots[choice.paired.unwrap()].name.clone()),
            room: room.map(|r| input.rooms[r].name.clone()),
        });
    }
    for (index, (was_placed, placement)) in placed.into_iter().zip(&schedule.placements).enumerate() {
        if index != section && was_placed && placement.time_slot.is_none() {
            edits.push(ProposedPlacement { section: input.sections[index].name.clone(), slot: None, room: None });
        }
    }
    Ok(edits)
}

/// Evaluate a draft against the caller's verified snapshot without mutating it.
pub fn preview_commit(
    snapshot: &Snapshot,
    request: &CommitRequest,
    actor: &str,
    college_admin: bool,
) -> Result<Option<ScoreReview>, CommitError> {
    preview_commit_with_score_guard(snapshot, request, actor, college_admin, true, None)
}

/// Validate a draft intended as a solver's starting point.
pub fn preview_commit_with_score_guard(
    snapshot: &Snapshot,
    request: &CommitRequest,
    actor: &str,
    college_admin: bool,
    enforce_scores: bool,
    limits: Option<&[String]>,
) -> Result<Option<ScoreReview>, CommitError> {
    PreviewBase::prepare(snapshot)?.preview(request, actor, college_admin, enforce_scores, limits)
}

/// Committed inputs and the policy projection from exactly the same snapshot.
pub struct PreviewBase {
    records: Records,
    authority: GrantBook,
}

impl PreviewBase {
    pub fn prepare(snapshot: &Snapshot) -> Result<Self, CommitError> {
        let (records, state) = snapshot_records(snapshot)?;
        let state = state.ok_or_else(|| invalid("missing committed authorization policy"))?;
        let Value::Term(term) = decode(records.get(b"term".as_slice()).ok_or_else(|| invalid("missing term"))?)? else {
            return Err(invalid("invalid term"));
        };
        let authority = GrantBook::from_wire(term.name, state).map_err(invalid)?.prepare_records(&records)?;
        Ok(Self { records, authority })
    }

    pub fn authority(&self) -> &GrantBook {
        &self.authority
    }

    pub fn preview(
        &self,
        request: &CommitRequest,
        actor: &str,
        college_admin: bool,
        enforce_scores: bool,
        limits: Option<&[String]>,
    ) -> Result<Option<ScoreReview>, CommitError> {
        if actor.is_empty() {
            return Err(CommitError::Unauthenticated);
        }
        if college_admin && (!self.authority.is_administrator(actor) || limits.is_some()) {
            return Err(CommitError::Forbidden);
        }
        let authority = CommitAuthority { book: &self.authority, limits, actor, college_admin, term: &request.term };
        let transaction = SchedulingTransaction::parse(resolve_meeting_ids(request, &self.records)?.as_ref())?;
        let mut records = apply_changes(&self.records, &transaction.changes)?;
        Ok(transaction
            .evaluate_with_scores(&self.records, &mut records, &authority, enforce_scores, enforce_scores, || {})?
            .review)
    }
}

pub(crate) fn snapshot_records(snapshot: &Snapshot) -> Result<(Records, Option<AuthorizationState>), CommitError> {
    let mut base = Records::new();
    let mut state = None;
    for leaf in &snapshot.leaves {
        let path = leaf.path.as_ref().ok_or_else(|| invalid("missing snapshot path"))?;
        if path.keys.first().is_some_and(|kind| kind.starts_with(b"prepared_")) {
            if path.keys[0] == b"prepared_solve_metadata" {
                base.insert(b"solve_metadata".to_vec(), leaf.value.clone());
            }
            continue;
        }
        let value = decode(&leaf.value)?;
        if let Value::Authorization(policy) = value {
            state = Some(policy);
        } else if let Some(key) = record_key(&value)
            && base.insert(key.into_bytes(), leaf.value.clone()).is_some()
        {
            return Err(invalid("duplicate editable snapshot record"));
        }
    }
    Ok((base, state))
}

/// A new shared participation starts with its own copy of the selected
/// options. Subsequent changes and separation retain that authored component.
fn materialize_join_members(base: &Records, records: &mut Records) -> Result<(), CommitError> {
    let mut copies = Vec::new();
    for (key, bytes) in
        records.range(b"section_meeting/".to_vec()..).take_while(|(key, _)| key.starts_with(b"section_meeting/"))
    {
        let Value::SectionMeeting(link) = decode(bytes)? else { continue };
        if link.meeting == link.code || records.contains_key(format!("meeting/{}", link.code).as_bytes()) {
            continue;
        }
        if base.contains_key(key) || link.contained {
            return Err(invalid(format!("join member {} requires an authored meeting", link.code)));
        }
        let Some(Value::Meeting(source)) =
            records.get(format!("meeting/{}", link.meeting).as_bytes()).map(|bytes| decode(bytes)).transpose()?
        else {
            continue;
        };
        copies.push(canonical(Record {
            value: Some(Value::Meeting(Meeting {
                code: link.code,
                rooms: source.rooms,
                room_tags: source.room_tags,
                slots: source.slots,
                slot_tags: source.slot_tags,
                requires_room: source.requires_room,
                ..Default::default()
            })),
        })?);
    }
    records.extend(copies);
    Ok(())
}

fn stable_meeting_ref(value: &str) -> Option<(&'static str, &str)> {
    match value.split_once(':')? {
        ("meeting-id", id) => Some(("meeting-id", id)),
        ("join-id", id) => Some(("join-id", id)),
        _ => None,
    }
}

pub(crate) fn has_stable_meeting_refs(request: &CommitRequest) -> bool {
    request.changes.iter().any(|change| {
        [change.before.as_ref(), change.after.as_ref()].into_iter().flatten().any(|record| {
            let has_id = |text| stable_meeting_ref(text).is_some();
            match &record.value {
                Some(Value::Assignment(a)) => has_id(&a.section),
                Some(Value::Meeting(m)) => has_id(&m.code),
                Some(Value::SectionMeeting(m)) => has_id(&m.code) || has_id(&m.meeting),
                _ => false,
            }
        })
    })
}

/// Resolve against the committed records used by assignment preconditions.
pub(crate) fn resolve_meeting_ids<'a>(
    request: &'a CommitRequest,
    base: &Records,
) -> Result<Cow<'a, CommitRequest>, CommitError> {
    if !has_stable_meeting_refs(request) {
        return Ok(Cow::Borrowed(request));
    }
    let mut ids = BTreeMap::new();
    let mut assignment_ids = BTreeMap::new();
    for (key, bytes) in base {
        if !key.starts_with(b"meeting/") && !key.starts_with(b"section_meeting/") {
            continue;
        }
        match decode(bytes)? {
            Value::Meeting(meeting) => {
                if let Some(id) = meeting.join_id {
                    assignment_ids.insert(("join-id", id.clone()), meeting.code.clone());
                    ids.insert(("join-id", id), meeting.code);
                }
            }
            Value::SectionMeeting(member) => {
                if let Some(id) = member.meeting_id {
                    ids.insert(("meeting-id", id.clone()), member.code.clone());
                    assignment_ids
                        .insert(("meeting-id", id), if member.contained { member.code } else { member.meeting });
                }
            }
            _ => {}
        }
    }
    let mut resolved = request.clone();
    for change in &mut resolved.changes {
        for record in [&mut change.before, &mut change.after].into_iter().flatten() {
            let resolve = |text: &mut String, prefix: &str, ids: &BTreeMap<_, String>| -> Result<(), CommitError> {
                if let Some((kind, id)) = stable_meeting_ref(text) {
                    let code = ids
                        .get(&(kind, id.to_owned()))
                        .ok_or_else(|| CommitError::Conflict(vec![format!("{prefix}/{text}").into_bytes()]))?;
                    text.clone_from(code);
                }
                Ok(())
            };
            match &mut record.value {
                Some(Value::Assignment(a)) => resolve(&mut a.section, "assignment", &assignment_ids)?,
                Some(Value::Meeting(m)) => resolve(&mut m.code, "meeting", &ids)?,
                Some(Value::SectionMeeting(m)) => {
                    if m.code.starts_with("join-id:") {
                        return Err(invalid("membership identity requires a meeting ID"));
                    }
                    resolve(&mut m.code, "section_meeting", &ids)?;
                    resolve(&mut m.meeting, "meeting", &ids)?;
                }
                _ => {}
            }
        }
    }
    Ok(Cow::Owned(resolved))
}

pub(crate) struct SchedulingTransaction {
    pub changes: Vec<Change>,
    pub renames: Vec<Rename>,
    policy_renames: Vec<(String, String)>,
    metadata: Option<SolveMetadata>,
    review: Option<ScoreReview>,
}

impl SchedulingTransaction {
    pub fn parse(request: &CommitRequest) -> Result<Self, CommitError> {
        if request.operation_id.is_empty() {
            return Err(invalid("operation ID is empty"));
        }
        let metadata = request.solve_metadata.clone();
        let review = request.score_review.clone();
        if review.as_ref().is_some_and(|review| review.expected_delta.len() != crate::score::PRIORITY_LEVELS) {
            return Err(invalid("score delta must have one count per priority"));
        }
        let mut changes = Vec::new();
        let mut renames = Vec::new();
        let mut policy_renames = Vec::new();
        for edit in request.changes.iter().cloned() {
            if edit.rename {
                let (source, target, rename) = rename(edit)?;
                policy_renames.push((key_text(&source.key)?.to_owned(), key_text(&target.key)?.to_owned()));
                changes.extend([source, target]);
                renames.push(rename);
            } else {
                changes.push(change(edit)?);
            }
        }
        let mut keys = BTreeSet::new();
        if changes.iter().any(|change| change.key.is_empty() || !keys.insert(&change.key)) {
            return Err(invalid("empty or duplicate change key"));
        }
        Ok(Self { changes, renames, policy_renames, metadata, review })
    }

    pub(crate) fn project_prior_placement(&self, base: &Records, records: &Records) -> Result<Published, CommitError> {
        let mut baseline = records.clone();
        materialize_join_members(base, &mut baseline)?;
        baseline.retain(|key, _| !key.starts_with(b"assignment/") && key != b"solve_metadata");
        if let Some(placement) = base.get(b"placement".as_slice()) {
            baseline.insert(b"placement".to_vec(), placement.clone());
        }
        baseline.extend(
            base.iter()
                .filter(|(key, _)| key.starts_with(b"assignment/"))
                .map(|(key, value)| (key.clone(), value.clone())),
        );
        cascade(&mut baseline, &self.renames)?;
        prepare(&baseline, &BTreeSet::new())
    }

    #[cfg(feature = "server")]
    pub fn evaluate(
        &self,
        base: &Records,
        records: &mut Records,
        authority: &CommitAuthority<'_>,
        preview_score: bool,
        authorized: impl FnOnce(),
    ) -> Result<EvaluatedTransaction, CommitError> {
        self.evaluate_with_scores(base, records, authority, preview_score, true, authorized)
    }

    pub(crate) fn evaluate_with_scores(
        &self,
        base: &Records,
        records: &mut Records,
        authority: &CommitAuthority<'_>,
        preview_score: bool,
        enforce_scores: bool,
        authorized: impl FnOnce(),
    ) -> Result<EvaluatedTransaction, CommitError> {
        let mut policy_renames = self.policy_renames.clone();
        let review = self.review.as_ref();
        let metadata = self.metadata.clone();
        let changes = &self.changes;
        let renames = &self.renames;
        materialize_join_members(base, records)?;
        let assignments: BTreeSet<_> = changes
            .iter()
            .filter_map(|change| change.key.strip_prefix(b"assignment/").and_then(|key| std::str::from_utf8(key).ok()))
            .collect();
        // Start from proposed inputs and restore old assignments
        // before applying the same identity rewrites to both states.
        let was_placed = base.contains_key(b"placement".as_slice());
        let is_placed = records.contains_key(b"placement".as_slice());
        let placement_write = was_placed != is_placed || (is_placed && !assignments.is_empty());
        if review.is_some() && !placement_write {
            return Err(invalid("score review requires a placement write"));
        }
        let baseline = if placement_write { Some(self.project_prior_placement(base, records)?) } else { None };
        let implicit_renames = cascade(records, renames)?;
        if !matches!(base.get(b"term".as_slice()).map(|term| decode(term)).transpose()?,
            Some(Value::Term(term)) if term.name == authority.term)
            || !matches!(records.get(b"term".as_slice()).map(|term| decode(term)).transpose()?,
                Some(Value::Term(term)) if term.name == authority.term)
        {
            return Err(invalid("term does not match the committed database"));
        }
        let personal = authority.explicit(base, records, changes, &policy_renames, &implicit_renames)?;
        for (_, target) in &mut policy_renames {
            if let Some((_, final_key)) = implicit_renames.iter().find(|(source, _)| source == target) {
                target.clone_from(final_key);
            }
        }
        policy_renames.extend(implicit_renames);
        if let Some(metadata) = metadata {
            if !records.contains_key(b"placement".as_slice())
                || (assignments.is_empty() && !changes.iter().any(|change| change.key == b"placement"))
            {
                return Err(invalid("placement metadata requires an assignment change or initial placement"));
            }
            records.insert(
                b"solve_metadata".to_vec(),
                Record { value: Some(Value::SolveMetadata(metadata)) }.encode_to_vec(),
            );
        } else if !assignments.is_empty() || !records.contains_key(b"placement".as_slice()) {
            records.remove(b"solve_metadata".as_slice());
        }
        let renamed_sections: BTreeMap<_, _> = policy_renames
            .iter()
            .filter_map(|(old, new)| Some((old.strip_prefix("meeting/")?, new.strip_prefix("meeting/")?)))
            .collect();
        let final_assignments =
            assignments.iter().map(|&section| renamed_sections.get(section).copied().unwrap_or(section)).collect();
        let next = prepare(records, &final_assignments)?;
        authority.effects(
            base,
            records,
            &next,
            PlacementChanges {
                assignments: &assignments,
                policy_renames: &policy_renames,
                renames,
                personal,
                baseline: baseline.as_ref(),
                enforce_scores,
            },
        )?;
        authorized();
        let score_delta = if let Some(baseline) = baseline.filter(|_| preview_score || review.is_some()) {
            let before = published_score(&baseline)?;
            let after = published_score(&next)?;
            let delta: Vec<_> = after.iter().zip(&before).map(|(a, b)| a - b).collect();
            if let Some(review) = review
                && delta != review.expected_delta
            {
                let changed: Vec<_> = delta
                    .iter()
                    .zip(&review.expected_delta)
                    .enumerate()
                    .filter(|(_, (actual, expected))| actual != expected)
                    .map(|(priority, (actual, expected))| format!("{priority}: expected {expected}, actual {actual}"))
                    .collect();
                return Err(CommitError::ScoreReview(format!(
                    "placement score delta changed at {}",
                    changed.join(", ")
                )));
            }
            Some(delta)
        } else {
            None
        };
        let eligibility_digest =
            if placement_write && (preview_score || review.is_some_and(|review| review.eligibility_digest.is_some())) {
                let digest = eligibility::digest(records, &next, &final_assignments)?;
                if let Some(expected) = review.and_then(|review| review.eligibility_digest.as_ref())
                    && expected != &digest
                {
                    return Err(CommitError::Conflict(vec![b"placement eligibility".to_vec()]));
                }
                Some(digest)
            } else {
                None
            };
        // Store the validated form so a reverted input edit
        // cannot revive a certificate that was invalidated.
        if let Some(leaf) =
            next.snapshot().leaves.iter().find(|leaf| {
                leaf.path.as_ref().is_some_and(|path| path.keys == [b"prepared_solve_metadata".as_slice()])
            })
        {
            records.insert(b"solve_metadata".to_vec(), leaf.value.clone());
        }
        Ok(EvaluatedTransaction {
            #[cfg(feature = "server")]
            published: next,
            #[cfg(feature = "server")]
            renames: policy_renames,
            review: score_delta.map(|expected_delta| ScoreReview { expected_delta, eligibility_digest }),
        })
    }
}

fn change(change: crate::wire::Change) -> Result<Change, CommitError> {
    let before = change.before.map(canonical).transpose()?;
    let after = change.after.map(canonical).transpose()?;
    let (key, _) = before.as_ref().or(after.as_ref()).ok_or_else(|| invalid("empty change"))?;
    if let Some((other, _)) = &after
        && other != key
    {
        return Err(invalid("record keys differ"));
    }
    if key == b"placement" && before.is_some() && after.is_some() {
        return Err(invalid("placement marker has no editable fields"));
    }
    Ok(Change { key: key.clone(), before: before.map(|(_, bytes)| bytes), after: after.map(|(_, bytes)| bytes) })
}

pub(crate) enum Rename {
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
}

fn rename(edit: crate::wire::Change) -> Result<(Change, Change, Rename), CommitError> {
    let before = edit.before.ok_or_else(|| invalid("rename requires a source before-value"))?;
    let after = edit.after.ok_or_else(|| invalid("rename requires a destination value"))?;
    let direction = match (before.value.as_ref(), after.value.as_ref()) {
        (Some(Value::Meeting(_)), Some(Value::Meeting(_))) => {
            return Err(invalid("use join management handoff instead of renaming a meeting"));
        }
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

pub(crate) fn cascade(records: &mut Records, renames: &[Rename]) -> Result<Vec<(String, String)>, CommitError> {
    if renames.is_empty() {
        return Ok(Vec::new());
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
    let mut moved = Vec::new();
    for mut value in values {
        let old_key = record_key(&value).expect("editable record");
        // Rewrite references on the prospective values. A concurrent edit
        // that already committed is retained, including on dependent rows.
        for rename in renames.iter().chain(&implicit) {
            match (rename, &mut value) {
                (rename, Value::Preferences(list)) => rename_preferences(rename, list),
                (Rename::Section(old, new), Value::Assignment(a)) => replace_selector(&mut a.section, old, new),
                (Rename::Section(old, new), Value::Section(s)) => {
                    replace(&mut s.code, old, new);
                }
                (Rename::Section(old, new), Value::SectionMeeting(link)) => {
                    replace_selector(&mut link.code, old, new);
                    replace_selector(&mut link.meeting, old, new);
                }
                (Rename::Section(old, new), Value::Meeting(m)) => {
                    replace_selector(&mut m.code, old, new);
                    for other in m
                        .overlaps
                        .iter_mut()
                        .map(|e| &mut e.other)
                        .chain(m.room_exceptions.iter_mut().map(|e| &mut e.other))
                    {
                        replace_selector(other, old, new);
                    }
                }
                (Rename::Section(old, new), Value::ConflictGroup(group)) => replace_all(&mut group.sections, old, new),
                (Rename::Department(old, new), Value::AntiConflict(rule)) => replace(&mut rule.department, old, new),
                (Rename::Program(old, new), Value::AntiConflict(rule)) => replace(&mut rule.program, old, new),
                (Rename::Section(old, new), Value::AntiConflict(rule)) => {
                    replace_selector(&mut rule.section, old, new);
                    for target in &mut rule.sections {
                        replace_selector(target, old, new);
                    }
                }
                (Rename::Faculty(old, new), Value::Course(course)) => replace_all(&mut course.faculty_pool, old, new),
                (Rename::Faculty(old, new), Value::Section(section)) => {
                    replace_all(&mut section.faculty, old, new);
                    for allocation in &mut section.allocations {
                        replace(&mut allocation.faculty, old, new);
                    }
                }
                (Rename::Faculty(old, new), Value::SectionMeeting(link)) => {
                    if let Some(roster) = &mut link.attending_faculty {
                        replace_all(&mut roster.names, old, new);
                    }
                }
                (Rename::Faculty(old, new), Value::Meeting(m)) => {
                    replace_all(&mut m.additional_faculty, old, new);
                    for name in m
                        .effects
                        .iter_mut()
                        .map(|e| &mut e.faculty)
                        .chain(m.overlaps.iter_mut().map(|e| &mut e.faculty))
                    {
                        replace(name, old, new);
                    }
                }
                (Rename::Room(old, new), Value::SectionMeeting(member)) => replace_all(&mut member.rooms, old, new),
                (Rename::Slot(old, new), Value::SectionMeeting(member)) => replace_all(&mut member.slots, old, new),
                (Rename::RoomTag(old, new), Value::SectionMeeting(member)) => {
                    replace_all(&mut member.room_tags, old, new)
                }
                (Rename::SlotTag(old, new), Value::SectionMeeting(member)) => {
                    replace_all(&mut member.slot_tags, old, new)
                }
                (Rename::Room(old, new), Value::Meeting(m)) => {
                    replace_all(&mut m.rooms, old, new);
                    for e in &mut m.room_exceptions {
                        replace(&mut e.room, old, new);
                    }
                }
                (Rename::Faculty(old, new), Value::Availability(availability)) => {
                    replace(&mut availability.faculty, old, new)
                }
                (Rename::Slot(old, new), Value::Availability(availability)) => {
                    replace_all(&mut availability.blocked_slots, old, new);
                }
                (Rename::Room(old, new), Value::RoomTag(tag)) => replace_all(&mut tag.rooms, old, new),
                (Rename::Room(old, new), Value::Assignment(assignment)) => {
                    if let Some(room) = &mut assignment.room {
                        replace(room, old, new);
                    }
                }
                (Rename::Slot(old, new), Value::Meeting(section)) => replace_all(&mut section.slots, old, new),
                (Rename::Slot(old, new), Value::SlotTag(tag)) => replace_all(&mut tag.slots, old, new),
                (Rename::Slot(old, new), Value::Assignment(assignment)) => replace(&mut assignment.slot, old, new),
                (Rename::Course(old, new), Value::Section(section)) => replace(&mut section.course, old, new),
                (Rename::Course(old, new), Value::Course(course)) => {
                    replace_all(&mut course.prerequisites, old, new);
                    replace_all(&mut course.corequisites, old, new);
                }
                (Rename::Course(old, new), Value::StudentGroup(group)) => {
                    for requirement in &mut group.requirements {
                        replace_all(&mut requirement.courses, old, new);
                    }
                }
                (Rename::Department(old, new), Value::StudentGroup(item)) => replace(&mut item.department, old, new),
                (Rename::Program(old, new), Value::StudentGroup(item)) => replace(&mut item.program, old, new),
                (Rename::Department(old, new), Value::Room(room)) => replace_all(&mut room.departments, old, new),
                (Rename::Course(old, new), Value::ConflictGroup(group)) => replace_all(&mut group.courses, old, new),
                (Rename::Course(old, new), Value::AntiConflict(rule)) => replace_all(&mut rule.courses, old, new),
                (Rename::RoomTag(old, new), Value::Meeting(section)) => replace_all(&mut section.room_tags, old, new),
                (Rename::RoomTag(old, new), Value::RoomTag(tag)) => replace(&mut tag.name, old, new),
                (Rename::SlotTag(old, new), Value::SlotTag(tag)) => replace(&mut tag.name, old, new),
                (Rename::SlotTag(old, new), Value::Meeting(section)) => replace_all(&mut section.slot_tags, old, new),
                (Rename::Department(old, new), Value::Faculty(item)) => replace(&mut item.department, old, new),
                (Rename::Department(old, new), Value::Meeting(m)) => {
                    if let Some(d) = &mut m.manager {
                        replace(d, old, new);
                    }
                }
                (Rename::Department(old, new), Value::Course(item)) => replace(&mut item.department, old, new),
                (Rename::Department(old, new), Value::Program(item)) => replace(&mut item.department, old, new),
                (Rename::Department(old, new), Value::ConflictGroup(item)) => replace(&mut item.department, old, new),
                (Rename::Program(old, new), Value::ConflictGroup(item)) => replace(&mut item.program, old, new),
                (Rename::Building(old, new), Value::Room(item)) => replace(&mut item.building, old, new),
                _ => {}
            }
        }
        let (key, encoded) = canonical(Record { value: Some(value) })?;
        if old_key.as_bytes() != key {
            moved.push((old_key, String::from_utf8(key.clone()).expect("canonical record key")));
        }
        if rewritten.insert(key.clone(), encoded).is_some() {
            return Err(CommitError::Conflict(vec![key]));
        }
    }
    if let Some(metadata) = records.remove(b"solve_metadata".as_slice()) {
        rewritten.insert(b"solve_metadata".to_vec(), metadata);
    }
    // Placement grants exist for every membership, even before placement.
    let virtual_assignments: Vec<_> = moved
        .iter()
        .filter_map(|(a, b)| {
            Some((
                format!("assignment/{}", a.strip_prefix("section_meeting/")?),
                format!("assignment/{}", b.strip_prefix("section_meeting/")?),
            ))
        })
        .collect();
    moved.extend(virtual_assignments);
    moved.sort_unstable();
    moved.dedup();
    *records = rewritten;
    Ok(moved)
}

fn rename_preferences(rename: &Rename, list: &mut crate::wire::FacultyPreferenceList) {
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
                    replace_selector(section, old, new);
                }
                if request.kind == PreferenceKind::UseSameTimePattern as i32 {
                    for target in &mut request.targets {
                        replace_selector(target, old, new);
                    }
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

fn replace_selector(value: &mut String, old: &str, new: &str) {
    if let Ok((owner, n)) = meetings::split_key(value)
        && owner == old
    {
        *value = format!("{new}.{n}");
    } else {
        replace(value, old, new);
    }
}

fn replace_all(values: &mut [String], old: &str, new: &str) {
    for value in values {
        replace(value, old, new);
    }
}

pub(crate) fn canonical(mut record: Record) -> Result<(Vec<u8>, Vec<u8>), CommitError> {
    let value = record.value.as_mut().ok_or_else(|| invalid("missing record value"))?;
    if let Value::StudentGroup(group) = value {
        if [&group.department, &group.program, &group.name]
            .iter()
            .any(|part| part.trim().is_empty() || part.contains('\0'))
            || !matches!(group.priority, Some(1..=9))
        {
            return Err(invalid("student group requires department, program, name and explicit priority 1–9"));
        }
        for requirement in &mut group.requirements {
            if requirement.courses.is_empty() {
                return Err(invalid("student requirement must name at least one course"));
            }
            requirement.courses.sort();
            requirement.courses.dedup();
        }
        return Ok((record_key(value).unwrap().into_bytes(), record.encode_to_vec()));
    }
    if let Value::ConflictGroup(group) = value {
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
        let key = record_key(value).expect("editable curriculum record");
        return Ok((key.into_bytes(), record.encode_to_vec()));
    }
    // Canonicalize semantic sets before encoding, independently of the order
    // in which the importer or editor supplied its values.
    let name = match value {
        Value::Term(term) => {
            term.holidays.sort();
            term.holidays.dedup();
            term.name.as_str()
        }
        Value::Department(item) => item.name.as_str(),
        Value::Program(item) => item.name.as_str(),
        Value::Building(item) => item.name.as_str(),
        Value::Course(course) => {
            canonicalize_relational_numbers([
                &mut course.minimum_credits,
                &mut course.maximum_credits,
                &mut course.workload_credits,
                &mut course.minimum_contact_hours,
                &mut course.maximum_contact_hours,
            ])?;
            if matches!((course.minimum_contact_hours, course.maximum_contact_hours), (Some(min), Some(max)) if min > max)
            {
                return Err(invalid("course contact-hour range is reversed"));
            }
            if matches!((course.minimum_credits, course.maximum_credits), (Some(min), Some(max)) if min > max) {
                return Err(invalid("minimum course credits exceed maximum"));
            }
            for keys in [
                &mut course.faculty_pool,
                &mut course.prerequisites,
                &mut course.corequisites,
                &mut course.rotations,
                &mut course.rotation_details,
            ] {
                keys.sort();
                keys.dedup();
            }
            course.code.as_str()
        }
        Value::Room(room) => {
            room.departments.sort();
            room.departments.dedup();
            room.name.as_str()
        }
        Value::Slot(slot) => slot.name.as_str(),
        Value::Section(section) => {
            canonicalize_relational_numbers([
                &mut section.credit_hours,
                &mut section.workload_credits,
                &mut section.contact_hours,
            ])?;
            match (&section.enrollment_term, section.historical_enrollment) {
                (None, None) => {}
                (Some(term), Some(_)) if !term.trim().is_empty() => {}
                _ => return Err(invalid("historical enrollment requires both a source term and a count")),
            }
            section.faculty.sort();
            section.faculty.dedup();
            section.allocations.sort_by(|a, b| a.faculty.cmp(&b.faculty));
            if section.allocations.windows(2).any(|pair| pair[0].faculty == pair[1].faculty) {
                return Err(invalid("duplicate teaching allocation"));
            }
            for allocation in &mut section.allocations {
                if section.faculty.binary_search(&allocation.faculty).is_err() {
                    return Err(invalid("teaching allocation requires an assigned instructor"));
                }
                validate_numeric_fields([Some(allocation.credits)])?;
                if allocation.credits == 0.0 {
                    allocation.credits = 0.0;
                }
            }
            section.code.as_str()
        }
        Value::RoomTag(tag) => {
            tag.rooms.sort();
            tag.rooms.dedup();
            tag.name.as_str()
        }
        Value::SlotTag(tag) => {
            tag.slots.sort();
            tag.slots.dedup();
            tag.name.as_str()
        }
        Value::Faculty(faculty) => {
            canonicalize_relational_numbers([
                &mut faculty.minimum_workload_credits,
                &mut faculty.maximum_workload_credits,
            ])?;
            if matches!((faculty.minimum_workload_credits, faculty.maximum_workload_credits), (Some(min), Some(max)) if min > max)
            {
                return Err(invalid("minimum faculty workload exceeds maximum"));
            }
            for release in &faculty.releases {
                if release.description.trim().is_empty() || !release.credits.is_finite() || release.credits <= 0.0 {
                    return Err(invalid("workload releases require a description and positive finite credits"));
                }
            }
            faculty.name.as_str()
        }
        Value::Availability(availability) => {
            availability.windows.sort_by_key(|window| (window.days, window.start, window.end));
            availability.windows.dedup();
            availability.blocked_slots.sort();
            availability.blocked_slots.dedup();
            availability.faculty.as_str()
        }
        Value::Preferences(list) => {
            if list.days > 127 || list.requests.len() > 90 {
                return Err(invalid("invalid faculty preference list"));
            }
            let mut shared_requests = 0;
            for request in &mut list.requests {
                use crate::wire::PreferenceKind as Kind;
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
                    || request.minutes.is_some_and(|minutes| !(51..=720).contains(&minutes))
                    || (!takes_targets && !request.targets.is_empty())
                {
                    return Err(invalid("invalid faculty preference request payload"));
                }
                shared_requests += usize::from(takes_partner);
                request.effective_priority = None;
                request.meetings.clear();
                request.targets.sort();
                request.targets.dedup();
            }
            if shared_requests > 1 {
                return Err(invalid("faculty preference list has more than one shared day-off request"));
            }
            list.faculty.as_str()
        }
        Value::Meeting(m) => {
            meetings::split_key(&m.code)?;
            canonicalize_relational_numbers([&mut m.contact_hours])?;
            for items in [&mut m.rooms, &mut m.room_tags, &mut m.slots, &mut m.slot_tags, &mut m.additional_faculty] {
                items.sort();
                items.dedup();
            }
            m.effects.sort_by(|a, b| a.faculty.cmp(&b.faculty));
            m.overlaps.sort_by(|a, b| (&a.faculty, &a.other).cmp(&(&b.faculty, &b.other)));
            m.room_exceptions.sort_by(|a, b| (&a.room, &a.other).cmp(&(&b.room, &b.other)));
            m.code.as_str()
        }
        Value::SectionMeeting(link) => {
            meetings::split_key(&link.code)?;
            meetings::split_key(&link.meeting)?;
            for names in [&mut link.rooms, &mut link.slots, &mut link.room_tags, &mut link.slot_tags] {
                names.sort();
                names.dedup();
            }
            if let Some(roster) = &mut link.attending_faculty {
                roster.names.sort();
                roster.names.dedup();
            }
            link.code.as_str()
        }
        Value::Assignment(assignment) => assignment.section.as_str(),
        Value::Placement(_) => "placement",
        Value::StudentGroup(_) | Value::ConflictGroup(_) => unreachable!("handled above"),
        Value::PreparedJoin(_)
        | Value::PreparedMeeting(_)
        | Value::SectionConflict(_)
        | Value::Diagnostic(_)
        | Value::PlacementScore(_)
        | Value::SolveMetadata(_)
        | Value::PreferenceReport(_)
        | Value::SubmissionHistory(_)
        | Value::Authorization(_) => {
            return Err(invalid("cannot write prepared records"));
        }
        Value::AntiConflict(rule) => {
            if [&rule.department, &rule.program, &rule.name].iter().any(|v| v.trim().is_empty() || v.contains('\0')) {
                return Err(invalid("anti-conflict requires a department, program and local name"));
            }
            if rule.priority >= 10 {
                return Err(invalid("invalid anti-conflict priority"));
            }
            for keys in [&mut rule.courses, &mut rule.sections] {
                keys.sort();
                keys.dedup();
            }
            rule.section.as_str()
        }
    };
    if name.trim().is_empty() || name.contains('\0') {
        return Err(invalid("empty or invalid natural key"));
    }
    let key = record_key(value).expect("editable canonical record");
    Ok((key.into_bytes(), record.encode_to_vec()))
}

fn validate_numeric_fields(values: impl IntoIterator<Item = Option<f64>>) -> Result<(), CommitError> {
    if values.into_iter().flatten().any(|value| !value.is_finite() || value < 0.0) {
        return Err(invalid("numeric scheduling fields must be finite and nonnegative"));
    }
    Ok(())
}

fn canonicalize_relational_numbers<'a>(
    values: impl IntoIterator<Item = &'a mut Option<f64>>,
) -> Result<(), CommitError> {
    for value in values {
        validate_numeric_fields([*value])?;
        if *value == Some(0.0) {
            *value = Some(0.0);
        }
    }
    Ok(())
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Value, CommitError> {
    Record::decode(bytes)
        .ok()
        .and_then(|record| record.value)
        .ok_or_else(|| invalid("invalid stored scheduling record"))
}

pub(crate) fn prepare(records: &Records, changed_assignments: &BTreeSet<&str>) -> Result<Published, CommitError> {
    let mut values = Vec::with_capacity(records.len());
    let mut leaves = Vec::with_capacity(records.len());
    for (key, bytes) in records {
        if key != b"solve_metadata" {
            values.push(decode(bytes)?);
            leaves.push(Leaf { path: Some(Path { keys: input_path(key) }), value: bytes.clone() });
        }
    }
    let mut sections = BTreeMap::new();
    let mut slots = BTreeMap::new();
    let mut rooms = BTreeSet::new();
    let mut room_tags = BTreeMap::new();
    let mut slot_tags = BTreeMap::new();
    let mut faculty = BTreeSet::new();
    let mut availability = BTreeMap::new();
    let mut preference_lists = BTreeMap::new();
    for value in &values {
        match value {
            Value::Section(section) => {
                sections.insert(section.code.as_str(), section.clone());
            }
            Value::Room(room) => {
                if !room.building.is_empty() && !records.contains_key(format!("building/{}", room.building).as_bytes())
                {
                    return Err(invalid(format!("room {} refers to unknown building {}", room.name, room.building)));
                }
                for department in &room.departments {
                    if !records.contains_key(format!("department/{department}").as_bytes()) {
                        return Err(invalid(format!("unknown department {department} for room {}", room.name)));
                    }
                }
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
                if !records.contains_key(format!("department/{}", record.department).as_bytes()) {
                    return Err(invalid(format!(
                        "unknown department {} for faculty {}",
                        record.department, record.name
                    )));
                }
                faculty.insert(record.name.as_str());
            }
            Value::Course(course) => {
                if !records.contains_key(format!("department/{}", course.department).as_bytes()) {
                    return Err(invalid(format!(
                        "unknown department {} for course {}",
                        course.department, course.code
                    )));
                }
                for name in &course.faculty_pool {
                    if !records.contains_key(format!("faculty/{name}").as_bytes()) {
                        return Err(invalid(format!("unknown faculty member {name} in pool for {}", course.code)));
                    }
                }
                for target in course.prerequisites.iter().chain(&course.corequisites) {
                    if !records.contains_key(format!("course/{target}").as_bytes()) {
                        return Err(invalid(format!("unknown requisite {target} for course {}", course.code)));
                    }
                }
            }
            Value::Program(program) => {
                if !records.contains_key(format!("department/{}", program.department).as_bytes()) {
                    return Err(invalid(format!(
                        "unknown department {} for program {}",
                        program.department, program.name
                    )));
                }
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
    if availability.keys().any(|name| !faculty.contains(name)) {
        return Err(invalid("availability refers to unknown faculty"));
    }
    if availability.values().flat_map(|record| &record.blocked_slots).any(|slot| !slots.contains_key(slot.as_str())) {
        return Err(invalid("availability blocks an unknown time slot"));
    }
    for section in sections.values() {
        if !records.contains_key(format!("course/{}", section.course).as_bytes()) {
            return Err(invalid(format!("invalid listing {}", section.code)));
        }
    }
    let mut meetings = Meetings::new(&values, &sections, &faculty)?;
    for (&key, section) in &mut meetings.domains {
        let raw = meetings.raw[key];
        for name in &raw.room_tags {
            section.rooms.extend(
                room_tags
                    .get(name.as_str())
                    .ok_or_else(|| invalid(format!("unknown room tag {name}")))?
                    .iter()
                    .cloned(),
            );
        }
        let mut explicit = section.slots.clone();
        for name in &raw.slot_tags {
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
        if section.rooms.iter().any(|name| !rooms.contains(name.as_str())) {
            return Err(invalid(format!("invalid room for {}", section.code)));
        }
        section.rooms.sort();
        section.rooms.dedup();
        section.slots.sort();
        section.slots.dedup();
        if section.faculty.iter().any(|name| !faculty.contains(name.as_str())) {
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
                !blocked
                    && (raw.effects.iter().any(|e| &e.faculty == teacher && e.skip_windows)
                        || explicit.contains(name)
                        || available(slots[name.as_str()], windows))
            })
        });
    }

    // Member requirements constrain one atomic placement. Compare patterns,
    // retaining the activity's spelling for assignment and solver identities.
    for value in &values {
        let Value::SectionMeeting(member) = value else { continue };
        let key = if member.contained { &member.code } else { &member.meeting };
        let domain = meetings.domains.get_mut(key.as_str()).expect("validated member");
        let filters = (&member.rooms, &member.room_tags, &member.slots, &member.slot_tags, false, false);
        let local = meetings
            .member_options
            .get(member.code.as_str())
            .map(|m| (&m.rooms, &m.room_tags, &m.slots, &m.slot_tags, m.requires_room, true));
        for (choices, groups, times, patterns, required, independent) in [Some(filters), local].into_iter().flatten() {
            if required || !choices.is_empty() || !groups.is_empty() {
                let mut allowed = BTreeSet::from_iter(choices.iter());
                for tag in groups {
                    allowed.extend(
                        room_tags.get(tag.as_str()).ok_or_else(|| invalid(format!("unknown room tag {tag}")))?.iter(),
                    );
                }
                if allowed.iter().any(|name| !rooms.contains(name.as_str())) {
                    return Err(invalid(format!("unknown room for {}", member.code)));
                }
                domain.rooms.retain(|name| allowed.contains(name));
                domain.requires_room = true;
                domain.reserves_room = !meetings.raw[key.as_str()].display_only;
            }
            if independent || !times.is_empty() || !patterns.is_empty() {
                let mut names = times.iter().collect::<Vec<_>>();
                for tag in patterns {
                    names.extend(
                        slot_tags.get(tag.as_str()).ok_or_else(|| invalid(format!("unknown slot tag {tag}")))?.iter(),
                    );
                }
                let mut allowed = BTreeSet::new();
                for name in names {
                    let slot = slots.get(name.as_str()).ok_or_else(|| invalid(format!("unknown slot {name}")))?;
                    allowed.insert((slot.days, slot.start, slot.duration));
                }
                domain.slots.retain(|name| {
                    let slot = slots[name.as_str()];
                    allowed.contains(&(slot.days, slot.start, slot.duration))
                });
            }
        }
    }
    for section in meetings.domains.values() {
        if section.rooms.iter().any(|room| !rooms.contains(room.as_str()))
            || section.room_shares.iter().any(|share| !section.rooms.contains(&share.room))
        {
            return Err(invalid(format!("invalid room for {}", section.code)));
        }
    }
    meetings.validate_containment(&slots)?;
    meetings.intersect_containment(&slots)?;
    let (conflicts, grouped) = prepare_conflicts(&values, &sections, &meetings)?;
    // Check against the complete hard graph, independent of instructor order.
    for (&key, raw) in &meetings.raw {
        let a = &meetings.domains[key];
        for effect in raw.effects.iter().filter(|e| e.skip_occupancy && !e.skip_preferences) {
            for (&other, b) in &meetings.domains {
                if key != other
                    && b.preference_faculty.contains(&effect.faculty)
                    && meetings.block(key).overlaps(meetings.block(other))
                    && conflicts.get(&ordered_pair(key, other)) != Some(&0)
                    && a.slots.iter().any(|x| b.slots.iter().any(|y| overlaps(slots[x.as_str()], slots[y.as_str()])))
                {
                    return Err(invalid(format!(
                        "overlapping preference roster for {}: {key} and {other}",
                        effect.faculty
                    )));
                }
            }
        }
    }
    let mut placed: Vec<(&PreparedMeeting, &crate::wire::Slot, Option<&str>, SectionBlock)> = Vec::new();
    let mut diagnostics = Vec::new();
    let mut room_penalties = BTreeMap::<String, BTreeMap<String, u32>>::new();
    let mut anti_conflicts = Vec::new();
    for value in &values {
        match value {
            Value::StudentGroup(group) => {
                let program = records
                    .get(format!("program/{}", group.program).as_bytes())
                    .map(|bytes| decode(bytes))
                    .transpose()?;
                if !matches!(program,Some(Value::Program(p)) if p.department == group.department) {
                    return Err(invalid(format!("invalid program {} for student group {}", group.program, group.name)));
                }
                for course in group.requirements.iter().flat_map(|r| &r.courses) {
                    if !records.contains_key(format!("course/{course}").as_bytes()) {
                        return Err(invalid(format!("unknown course {course} in student group {}", group.name)));
                    }
                }
            }
            Value::ConflictGroup(group) => {
                let program = records
                    .get(format!("program/{}", group.program).as_bytes())
                    .map(|bytes| decode(bytes))
                    .transpose()?;
                if !matches!(program, Some(Value::Program(program)) if program.department == group.department) {
                    return Err(invalid(format!(
                        "invalid program {} for conflict group {}",
                        group.program, group.name
                    )));
                }
                if group.courses.iter().any(|course| !records.contains_key(format!("course/{course}").as_bytes())) {
                    return Err(invalid(format!("unknown course in conflict group {}", group.name)));
                }
            }
            Value::AntiConflict(rule) => {
                let owner =
                    records.get(format!("program/{}", rule.program).as_bytes()).map(|v| decode(v)).transpose()?;
                if !matches!(owner,Some(Value::Program(p)) if p.department==rule.department) {
                    return Err(invalid(format!("invalid program for anti-conflict {}", rule.name)));
                }
                meetings.single(&rule.section)?;
                let source = meetings.matching(&rule.section)?.first().copied();
                if source.is_none() {
                    diagnostics.push((
                        rule.section.as_str(),
                        "inactive_anti_conflict",
                        format!(
                            "{}/{}/{} source {} does not participate in matching",
                            rule.department, rule.program, rule.name, rule.section
                        ),
                    ));
                }
                let mut targets = BTreeSet::new();
                let mut inactive = Vec::new();
                for key in &rule.sections {
                    let selected = meetings.matching(key)?;
                    if selected.is_empty() {
                        inactive.push(key.as_str());
                    }
                    targets.extend(selected);
                }
                for course in &rule.courses {
                    if !records.contains_key(format!("course/{course}").as_bytes()) {
                        return Err(invalid(format!("unknown anti-conflict course {course}")));
                    }
                    for listing in sections.values().filter(|s| s.course == *course) {
                        targets.extend(meetings.matching(&listing.code)?);
                    }
                }
                if !inactive.is_empty() {
                    diagnostics.push((
                        &rule.section,
                        "inactive_anti_targets",
                        format!(
                            "{}/{}/{} has no matching participation for {}",
                            rule.department,
                            rule.program,
                            rule.name,
                            inactive.join(", ")
                        ),
                    ));
                }
                if let Some(single) = source {
                    targets.remove(single);
                    anti_conflicts.push((single, rule, targets));
                }
            }
            Value::PreparedJoin(_)
            | Value::PreparedMeeting(_)
            | Value::SectionConflict(_)
            | Value::Diagnostic(_)
            | Value::PlacementScore(_)
            | Value::SolveMetadata(_)
            | Value::PreferenceReport(_)
            | Value::SubmissionHistory(_)
            | Value::Authorization(_) => {
                return Err(invalid("unexpected stored prepared record"));
            }
            Value::Preferences(list) => {
                if !faculty.contains(list.faculty.as_str()) {
                    return Err(invalid(format!("unknown faculty {}", list.faculty)));
                }
                let mut prepared = list.clone();
                for (position, request) in prepared.requests.iter_mut().enumerate() {
                    if request.slot.as_deref().is_some_and(|key| !slots.contains_key(key)) {
                        return Err(invalid(format!("unknown preference target for {}", list.faculty)));
                    }
                    let counted = |key: &str| meetings.domains[key].preference_faculty.contains(&list.faculty);
                    if let Some(selector) = &request.section {
                        request.meetings =
                            meetings.select(selector)?.into_iter().filter(|k| counted(k)).map(str::to_owned).collect();
                    }
                    if request.kind == PreferenceKind::UseSameTimePattern as i32 {
                        let mut keys = BTreeSet::new();
                        for selector in &request.targets {
                            if let Some(key) = meetings.single(selector)?
                                && counted(key)
                            {
                                keys.insert(key.to_owned());
                            }
                        }
                        request.targets = keys.into_iter().collect();
                    }
                    if request.kind == PreferenceKind::WantSameDayOffAs as i32 {
                        let partner = request
                            .other_faculty
                            .as_deref()
                            .ok_or_else(|| invalid("missing shared day-off partner"))?;
                        if partner == list.faculty || !faculty.contains(partner) {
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
                            leaves.push(leaf(
                                ["diagnostic", &format!("faculty\0{}\0shared_day_off\0{position}", list.faculty)],
                                Record {
                                    value: Some(Value::Diagnostic(crate::wire::Diagnostic {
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
                        if request.kind == PreferenceKind::AvoidSectionInRooms as i32 {
                            for section in &request.meetings {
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
                }
                leaves.push(leaf(
                    ["prepared_preferences", &list.faculty],
                    Record { value: Some(Value::Preferences(prepared)) }.encode_to_vec(),
                ));
            }
            Value::Assignment(assignment) => {
                let changed = changed_assignments.contains(assignment.section.as_str());
                let section = meetings.domains.get(assignment.section.as_str());
                let slot = slots.get(assignment.slot.as_str());
                let eligible = section.zip(slot).filter(|(section, _)| {
                    section.slots.contains(&assignment.slot)
                        && !assignment.room.as_ref().map_or(section.requires_room, |room| !section.rooms.contains(room))
                });
                if !records.contains_key(b"placement".as_slice()) {
                    return Err(invalid("assignment requires a placement"));
                }
                // Retain the raw record for optimistic repairs, even when
                // the current inputs can no longer support its assignment.
                if let Some((section, slot)) = eligible {
                    let block = meetings.block(&section.code);
                    let conflict = placed.iter().find(|&&(other, other_slot, other_room, other_block)| {
                        block.overlaps(other_block)
                            && overlaps(slot, other_slot)
                            && (section.reserves_room
                                && other.reserves_room
                                && assignment.room.as_deref().is_some_and(|room| {
                                    Some(room) == other_room
                                        && !section
                                            .room_shares
                                            .iter()
                                            .any(|share| share.room == room && share.other == other.code)
                                })
                                || conflicts.get(&ordered_pair(&other.code, &section.code)) == Some(&0))
                    });
                    if let Some(&(other, _, _, _)) = conflict {
                        let detail = format!("placement conflict for {} and {}", section.code, other.code);
                        if changed || changed_assignments.contains(other.code.as_str()) {
                            return Err(invalid(detail));
                        }
                        diagnostics.push((assignment.section.as_str(), "placement_conflict", detail));
                    } else {
                        placed.push((section, *slot, assignment.room.as_deref(), block));
                    }
                } else {
                    let detail = format!("invalid assignment for {}", assignment.section);
                    if changed {
                        return Err(invalid(detail));
                    }
                    diagnostics.push((assignment.section.as_str(), "invalid_assignment", detail));
                }
            }
            _ => {}
        }
    }
    for section in meetings.domains.values() {
        let empty = |choices: &str| {
            if section.listings.len() > 1 {
                format!("{} have no common eligible {choices}", section.listings.join(", "))
            } else {
                format!("{} has no eligible {choices}", section.code)
            }
        };
        if section.slots.is_empty() {
            diagnostics.push((&section.code, "empty_time_domain", empty("times")));
        }
        if section.requires_room && section.rooms.is_empty() {
            diagnostics.push((&section.code, "empty_room_domain", empty("rooms")));
        }
        let mut prepared = section.clone();
        if let Some(penalties) = room_penalties.remove(&section.code) {
            prepared.room_penalties = penalties
                .into_iter()
                .filter(|(room, _)| section.rooms.binary_search(room).is_ok())
                .map(|(room, priority)| crate::wire::RoomPenalty { room, priority })
                .collect();
        }
        leaves.push(leaf(
            ["prepared_meeting", &section.code],
            Record { value: Some(Value::PreparedMeeting(prepared)) }.encode_to_vec(),
        ));
    }
    let mut joined = BTreeMap::<&str, Vec<_>>::new();
    for value in &values {
        if let Value::SectionMeeting(member) = value {
            joined.entry(&member.meeting).or_default().push(member);
        }
    }
    for (code, members) in joined {
        let Some(id) = meetings.raw[code].join_id.as_deref().filter(|_| members.len() >= 2) else { continue };
        let Some(meeting_ids) = members.iter().map(|member| member.meeting_id.clone()).collect::<Option<Vec<_>>>()
        else {
            // Newly created members get their IDs under the writer lock.
            continue;
        };
        let join = PreparedJoin {
            id: id.to_owned(),
            schedule: code.to_owned(),
            manager: meetings.domains[code].department.clone(),
            members: members.iter().map(|member| member.code.clone()).collect(),
            meeting_ids,
            contained: members.iter().find(|member| member.contained).map(|member| member.code.clone()),
            cross_listed: meetings.raw[code].cross_listed,
        };
        leaves.push(leaf(["prepared_join", id], Record { value: Some(Value::PreparedJoin(join)) }.encode_to_vec()));
    }
    for rule in grouped {
        leaves.push(leaf(
            ["prepared_section_conflict", &format!("{}\0{}\0group", rule.first, rule.second)],
            Record { value: Some(Value::SectionConflict(rule)) }.encode_to_vec(),
        ));
    }
    for ((first, second), priority) in conflicts {
        leaves.push(leaf(
            ["prepared_section_conflict", &format!("{first}\0{second}")],
            Record {
                value: Some(Value::SectionConflict(crate::wire::SectionConflict {
                    first: first.into(),
                    second: second.into(),
                    priority,
                    ..Default::default()
                })),
            }
            .encode_to_vec(),
        ));
    }
    let mut placed_slots: BTreeMap<_, _> =
        placed.iter().map(|(section, slot, _, _)| (section.code.as_str(), slot.name.as_str())).collect();
    // Removing a matching target can invalidate another hard anti-conflict.
    loop {
        let mut removed = false;
        for (&short, &long) in &meetings.contained {
            let valid = match (placed_slots.get(short), placed_slots.get(long)) {
                (None, None) => true,
                (Some(a), Some(b)) => {
                    let room =
                        |key: &str| placed.iter().find(|(s, _, _, _)| s.code == key).and_then(|(_, _, room, _)| *room);
                    meetings::compatible(slots[a], slots[b]) && room(short) == room(long)
                }
                _ => false,
            };
            if !valid {
                let detail = format!("place {short} and {long} together with compatible times and the same room");
                if changed_assignments.contains(short) || changed_assignments.contains(long) {
                    return Err(invalid(detail));
                }
                for key in [short, long] {
                    if placed_slots.remove(key).is_some() {
                        diagnostics.push((key, "invalid_assignment", detail.clone()));
                        removed = true;
                    }
                }
            }
        }
        for (single, rule, group) in &anti_conflicts {
            if rule.priority != 0 {
                continue;
            }
            let Some(slot) = placed_slots.get(single) else { continue };
            let block = meetings.block(single);
            let mut targets = group
                .iter()
                .filter(|target| block.overlaps(meetings.block(target)))
                .filter_map(|target| placed_slots.get(target))
                .peekable();
            if targets.peek().is_some() && !targets.any(|target| target == slot) {
                let detail = format!("hard anti-conflict violated for {single}");
                if changed_assignments.contains(single)
                    || group.iter().any(|target| changed_assignments.contains(target))
                {
                    return Err(invalid(detail));
                }
                placed_slots.remove(single);
                diagnostics.push((*single, "hard_anti_conflict", detail));
                removed = true;
            }
        }
        if !removed {
            break;
        }
    }
    for (single, rule, group) in anti_conflicts {
        if group.is_empty() {
            continue;
        }
        leaves.push(leaf(
            ["prepared_anti_conflict", &format!("{}\0{}\0{}", rule.department, rule.program, rule.name)],
            Record {
                value: Some(Value::AntiConflict(crate::wire::AntiConflict {
                    section: single.into(),
                    department: rule.department.clone(),
                    program: rule.program.clone(),
                    name: rule.name.clone(),
                    priority: rule.priority,
                    courses: vec![],
                    sections: group.into_iter().map(str::to_owned).collect(),
                })),
            }
            .encode_to_vec(),
        ));
    }
    let mut grouped = BTreeMap::new();
    for (section, code, detail) in diagnostics {
        grouped.entry((section, code)).or_insert_with(Vec::new).push(detail);
    }
    for ((section, code), details) in grouped {
        let detail = details.join("\n");
        leaves.push(leaf(
            ["diagnostic", &format!("section\0{section}\0{code}")],
            Record {
                value: Some(Value::Diagnostic(crate::wire::Diagnostic {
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
            let snapshot = crate::wire::Snapshot { root: None, leaves };
            validate_solve_metadata(&snapshot, &values, &mut metadata)?;
            leaves = snapshot.leaves;
            leaves.push(leaf(
                ["prepared_solve_metadata"],
                Record { value: Some(Value::SolveMetadata(metadata)) }.encode_to_vec(),
            ));
        }
    }
    Published::new(leaves).map_err(invalid)
}

fn validate_solve_metadata(
    snapshot: &crate::wire::Snapshot,
    values: &[Value],
    metadata: &mut crate::wire::SolveMetadata,
) -> Result<(), CommitError> {
    use crate::solve_metadata::{assignment_hash, objective_hash};

    if !metadata.optimum_score_prefix.is_empty() {
        let score = snapshot.leaves.last().ok_or_else(|| invalid("missing placement score"))?;
        let Value::PlacementScore(score) = decode(&score.value)? else {
            return Err(invalid("missing placement score"));
        };
        let assignments = values
            .iter()
            .filter_map(|value| if let Value::Assignment(assignment) = value { Some(assignment) } else { None });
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
        if leaf.path.as_ref().is_some_and(|path| path.keys == [b"prepared_placement_score".as_slice()])
            && let Value::PlacementScore(score) = decode(&leaf.value)?
        {
            return Ok(score.levels);
        }
    }
    let source = SolverSnapshot::decode(published.snapshot().clone()).map_err(|error| invalid(error.to_string()))?;
    if source.placement_exists {
        return Err(invalid("missing placement score"));
    }
    Ok(Schedule::new(&source.input).score.levels.map(i32::from).to_vec())
}

fn add_placement_score(leaves: &mut Vec<Leaf>) -> Result<(), CommitError> {
    use crate::wire::{PlacementScore, Snapshot};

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
        ["prepared_placement_score"],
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
    leaf.path.as_ref().is_some_and(|path| path.keys.first().is_some_and(|kind| kind == b"prepared_preferences"))
}

fn balance_preferences(leaves: &mut Vec<Leaf>) -> Result<(), CommitError> {
    use crate::score::Criterion;
    use crate::wire::Snapshot;

    // The transient compact input uses the same solver conversion as
    // clients. Export ranks by faculty name and existing request position.
    let snapshot = Snapshot { root: None, leaves: leaves.to_vec() };
    let prepared = crate::prepared_input::SolverSnapshot::for_rebucketing(snapshot)
        .map_err(|error| invalid(format!("preparing faculty preferences: {error}")))?;
    if let Some(text) = prepared.preference_report {
        leaves.push(leaf(
            ["prepared_preference_report"],
            Record { value: Some(Value::PreferenceReport(crate::wire::PreferenceReport { text })) }.encode_to_vec(),
        ));
    }
    let input = prepared.input;
    for index in prepared.deferred_preferences {
        let faculty = &input.faculty[index].name;
        leaves.push(leaf(
            ["diagnostic", &format!("faculty\0{faculty}\0preference_balancing")],
            Record {
                value: Some(Value::Diagnostic(crate::wire::Diagnostic {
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

// Only the first slash separates the record type from its natural key.
fn input_path(key: &[u8]) -> Vec<Vec<u8>> {
    key.splitn(2, |&byte| byte == b'/').map(<[u8]>::to_vec).collect()
}

pub(crate) fn leaf<'a>(path: impl IntoIterator<Item = &'a str>, value: Vec<u8>) -> Leaf {
    Leaf { path: Some(Path { keys: path.into_iter().map(|part| part.as_bytes().to_vec()).collect() }), value }
}

fn overlaps(a: &crate::wire::Slot, b: &crate::wire::Slot) -> bool {
    a.days & b.days != 0 && a.start < b.start + b.duration && b.start < a.start + a.duration
}

fn available(slot: &crate::wire::Slot, windows: &[crate::wire::AvailabilityWindow]) -> bool {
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

type PreparedConflicts<'a> = (BTreeMap<SectionPair<'a>, u32>, Vec<SectionConflict>);

fn prepare_conflicts<'a>(
    values: &'a [Value],
    sections: &'a BTreeMap<&str, crate::wire::Section>,
    meetings: &Meetings<'a>,
) -> Result<PreparedConflicts<'a>, CommitError> {
    collect_conflicts(values, sections, meetings, None)
}

// Capture provenance only when explaining a returned candidate. This keeps
// strings and rule membership out of the normal solver and publication.
type Reasons = BTreeMap<(String, String), BTreeSet<String>>;

#[cfg(feature = "server")]
pub(crate) fn explain_coverage(records: &Records, report: &mut crate::wire::CoverageReport) -> Result<(), CommitError> {
    let mut reasons = Reasons::new();
    for omitted in &report.omissions {
        for other in omitted.trials.iter().flat_map(|trial| &trial.displaced) {
            let (a, b) = ordered_pair(&omitted.section, &other.section);
            reasons.entry((a.into(), b.into())).or_default();
        }
    }
    if reasons.is_empty() {
        return Ok(());
    }
    let values = records
        .iter()
        .filter(|(key, _)| {
            [
                b"section/".as_slice(),
                b"meeting/",
                b"section_meeting/",
                b"faculty/",
                b"course/",
                b"conflict_group/",
                b"student_group/",
            ]
            .iter()
            .any(|prefix| key.starts_with(prefix))
        })
        .map(|(_, bytes)| decode(bytes))
        .collect::<Result<Vec<_>, _>>()?;
    let mut sections = BTreeMap::new();
    let mut faculty = BTreeSet::new();
    for value in &values {
        match value {
            Value::Section(s) => {
                sections.insert(s.code.as_str(), s.clone());
            }
            Value::Faculty(f) => {
                faculty.insert(f.name.as_str());
            }
            _ => {}
        }
    }
    let meetings = Meetings::new(&values, &sections, &faculty)?;
    collect_conflicts(&values, &sections, &meetings, Some(&mut reasons))?;
    for omitted in &mut report.omissions {
        for other in omitted.trials.iter_mut().flat_map(|trial| &mut trial.displaced) {
            let (a, b) = ordered_pair(&omitted.section, &other.section);
            other.reasons.extend(reasons[&(a.into(), b.into())].iter().cloned());
        }
    }
    Ok(())
}

fn collect_conflicts<'a>(
    values: &'a [Value],
    sections: &'a BTreeMap<&str, crate::wire::Section>,
    meetings: &Meetings<'a>,
    mut reasons: Option<&mut Reasons>,
) -> Result<PreparedConflicts<'a>, CommitError> {
    let groups: BTreeMap<GroupKey<'_>, &ConflictGroup> = values
        .iter()
        .filter_map(|value| {
            let Value::ConflictGroup(group) = value else { return None };
            Some(((group.department.as_str(), group.program.as_str(), group.name.as_str()), group))
        })
        .collect();
    // Keep generated rules out of the authored include namespace, even on name collisions.
    let mut projected = Vec::new();
    for value in values {
        let Value::StudentGroup(group) = value else { continue };
        if !group.enabled {
            continue;
        }
        let priority = group
            .priority
            .filter(|p| (1..=9).contains(p))
            .ok_or_else(|| invalid("student group requires a priority from 1 through 9"))?;
        let clique = ConflictGroup {
            department: group.department.clone(),
            program: group.program.clone(),
            name: group.name.clone(),
            priority,
            courses: group.requirements.iter().flat_map(|r| r.courses.iter().cloned()).collect(),
            ..Default::default()
        };
        for requirement in &group.requirements {
            if requirement.courses.len() > 1 {
                projected.push(ConflictGroup {
                    department: group.department.clone(),
                    program: group.program.clone(),
                    courses: requirement.courses.clone(),
                    reduction: Some(10),
                    ..Default::default()
                });
            }
        }
        projected.push(clique);
    }
    let mut hard_groups = BTreeMap::<_, Vec<_>>::new();
    let mut per_program = BTreeMap::<_, (Option<u32>, u32)>::new();
    for group in groups.values().copied().chain(&projected) {
        let mut selectors = ListingSelectors::default();
        let mut visited = BTreeSet::new();
        let mut pending = vec![group];

        // Includes contribute membership only. The outer group's own
        // action and priority apply to every imported member.
        while let Some(member) = pending.pop() {
            if !visited.insert(member.name.as_str()) {
                continue;
            }
            selectors.courses.extend(member.courses.iter().map(String::as_str));
            selectors.explicit.extend(member.sections.iter().map(String::as_str));
            for name in &member.includes {
                pending.push(
                    *groups
                        .get(&(group.department.as_str(), group.program.as_str(), name.as_str()))
                        .ok_or_else(|| invalid(format!("unknown conflict include {name} in {}", member.name)))?,
                );
            }
        }
        if selectors.explicit.iter().any(|section| !meetings.all.contains_key(section)) {
            return Err(invalid(format!("unknown section in conflict group {}", group.name)));
        }
        let members: Vec<_> =
            sections.values().filter(|section| selectors.selects(&section.code, &section.course)).collect();
        let explicit = selectors.explicit;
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
                if reasons.is_some() && group.priority == 0 && group.reduction.is_none() {
                    hard_groups.entry((first.code.as_str(), second.code.as_str())).or_default().push(group);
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
        .filter_map(|value| {
            let Value::Course(course) = value else { return None };
            Some((course.code.as_str(), course))
        })
        .collect();

    // Count student choices by original course, even for unscheduled
    // sections.
    let mut choices = BTreeMap::<_, BTreeSet<_>>::new();
    for section in sections.values() {
        choices.entry(section.course.as_str()).or_default().insert(section.code.as_str());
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

    let mut hard_offerings = BTreeMap::<_, BTreeSet<_>>::new();
    let mut offering_pairs = BTreeMap::<_, u32>::new();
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
            let a = &sections[first];
            let b = &sections[second];
            if a.code != b.code && section_block(a).overlaps(section_block(b)) {
                let pair = ordered_pair(&a.code, &b.code);
                if priority == 0
                    && let Some(groups) = hard_groups.remove(&(first, second))
                {
                    for g in groups {
                        hard_offerings
                            .entry(pair)
                            .or_default()
                            .insert(format!("Curriculum group {} / {} / {}", g.department, g.program, g.name));
                    }
                }
                offering_pairs.entry(pair).and_modify(|old| *old = (*old).min(priority)).or_insert(priority);
            }
        }
    }
    let mut merged = BTreeMap::new();
    let mut grouped = Vec::new();
    for ((first, second), priority) in offering_pairs {
        let left = &meetings.curriculum[first];
        let right = &meetings.curriculum[second];
        if left.is_empty() || right.is_empty() {
            continue;
        }
        if priority == 0 {
            for &a in left {
                for &b in right {
                    if a == b {
                        continue;
                    }
                    let pair = ordered_pair(a, b);
                    if let Some(map) = reasons.as_deref_mut()
                        && let Some(entries) = map.get_mut(&(pair.0.into(), pair.1.into()))
                        && let Some(groups) = hard_offerings.get(&(first, second))
                    {
                        entries.extend(groups.iter().cloned());
                    }
                    merged.insert(pair, 0);
                }
            }
        } else if left.len() == 1
            && right.len() == 1
            && meetings.domains[left[0]].listings.len() == 1
            && meetings.domains[right[0]].listings.len() == 1
        {
            merged.entry(ordered_pair(left[0], right[0])).or_insert(priority);
        } else {
            grouped.push(SectionConflict {
                first: first.into(),
                second: second.into(),
                priority,
                first_meetings: left.iter().map(|s| s.to_string()).collect(),
                second_meetings: right.iter().map(|s| s.to_string()).collect(),
            });
        }
    }
    for (listing, group) in &meetings.within {
        for (i, &a) in group.iter().enumerate() {
            for &b in &group[i + 1..] {
                let pair = ordered_pair(a, b);
                if let Some(map) = reasons.as_deref_mut()
                    && let Some(entries) = map.get_mut(&(pair.0.into(), pair.1.into()))
                {
                    entries.insert(format!("Both meetings required by {listing}"));
                }
                merged.insert(pair, 0);
            }
        }
    }
    // Faculty overlaps dominate any softer curriculum rule for the
    // same physical pair and belong in the shared prepared contract.
    let mut taught = BTreeMap::<_, Vec<_>>::new();
    for (&key, domain) in &meetings.domains {
        for name in &domain.faculty {
            taught.entry(name.as_str()).or_default().push(key);
        }
    }
    for (faculty, schedule) in taught {
        for (index, first) in schedule.iter().enumerate() {
            for second in &schedule[index + 1..] {
                let pair = ordered_pair(first, second);
                let waived = |key: &str, other: &str| {
                    let m = meetings.raw[key];
                    m.effects.iter().any(|e| e.faculty == faculty && e.skip_occupancy)
                        || m.overlaps.iter().any(|e| e.faculty == faculty && e.other == other)
                };
                if waived(first, second) || waived(second, first) {
                    continue;
                }
                if let Some(map) = reasons.as_deref_mut()
                    && let Some(entries) = map.get_mut(&(pair.0.into(), pair.1.into()))
                {
                    entries.insert(format!("Instructor {faculty}"));
                }
                merged.insert(pair, 0);
            }
        }
    }
    merged.retain(|&(a, b), _| {
        meetings.block(a).overlaps(meetings.block(b))
            && meetings.contained.get(a) != Some(&b)
            && meetings.contained.get(b) != Some(&a)
    });
    Ok((merged, grouped))
}

fn section_block(section: &crate::wire::Section) -> SectionBlock {
    SectionBlock::from_code(&section.code)
}

fn ordered_pair<'a>(a: &'a str, b: &'a str) -> SectionPair<'a> {
    if a < b { (a, b) } else { (b, a) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{
        ConflictGroup, Course, FacultyEffect, FacultyOverlap, Meeting, Section, SectionMeeting, StudentGroup,
        StudentRequirement,
    };

    fn courses<const N: usize>(codes: [&str; N]) -> [Value; N] {
        codes.map(|code| {
            Value::Course(Course { code: code.into(), department: "Computing".into(), ..Default::default() })
        })
    }
    fn owned(code: &str) -> [Value; 2] {
        [
            Value::Meeting(Meeting { code: code.into(), ..Default::default() }),
            Value::SectionMeeting(SectionMeeting { code: code.into(), meeting: code.into(), ..Default::default() }),
        ]
    }
    #[test]
    fn shared_meetings_preserve_choices_sibling_edges_and_curriculum_flags() {
        let sections = BTreeMap::from(
            ["A-01B", "A-02B", "B-01"]
                .map(|code| (code, Section { code: code.into(), course: code[..1].into(), ..Default::default() })),
        );
        let mut values = vec![Value::ConflictGroup(ConflictGroup {
            courses: vec!["A".into(), "B".into()],
            priority: 1,
            ..Default::default()
        })];
        for code in ["A-01B.1", "A-01B.2", "A-01B.3", "A-02B.1", "B-01.1"] {
            values.extend(owned(code));
        }
        values.push(Value::SectionMeeting(SectionMeeting {
            code: "A-02B.2".into(),
            meeting: "A-01B.2".into(),
            reason: "Separate matching group".into(),
            participates_in_matching: Some(false),
            ..Default::default()
        }));
        values.extend(courses(["A", "B"]));
        let meetings = Meetings::new(&values, &sections, &BTreeSet::new()).unwrap();
        assert_eq!(meetings.domains["A-01B.2"].listings, ["A-01B", "A-02B"]);
        assert_eq!(meetings.single("A-02B.2").unwrap(), Some("A-01B.2"));
        assert!(meetings.single("A-01B").is_err());
        assert_eq!(meetings.single("A-01B.1").unwrap(), Some("A-01B.1"));
        assert_eq!(meetings.block("A-01B.3"), SectionBlock::B);
        assert_eq!(meetings.matching("A-02B").unwrap(), ["A-02B.1"]);
        assert!(meetings.matching("A-02B.2").unwrap().is_empty());
        assert_eq!(meetings.matching("A-01B.2").unwrap(), ["A-01B.2"]);
        let (edges, groups) = prepare_conflicts(&values, &sections, &meetings).unwrap();
        assert_eq!(edges.len(), 4);
        assert_eq!(edges[&("A-01B.2", "A-01B.3")], 0);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].priority, 6);
        assert_eq!(groups[0].first_meetings.len(), 3);
        assert_eq!(groups[1].first_meetings.len(), 2);
        for v in &mut values {
            if let Value::SectionMeeting(link) = v {
                match link.code.as_str() {
                    "A-01B.3" => {
                        link.reason = "Optional".into();
                        link.participates_in_curriculum = Some(false)
                    }
                    "A-02B.2" => link.within_section = Some(false),
                    _ => {}
                }
            }
        }
        let meetings = Meetings::new(&values, &sections, &BTreeSet::new()).unwrap();
        let (edges, groups) = prepare_conflicts(&values, &sections, &meetings).unwrap();
        assert_eq!((edges.len(), groups[0].first_meetings.len()), (3, 2));
        assert_eq!(edges[&("A-01B.2", "A-01B.3")], 0);
        assert_eq!(groups[1].first_meetings.len(), 2);
    }

    #[test]
    fn faculty_waiver_preserves_other_teachers_and_curriculum() {
        let sections = BTreeMap::from(["A", "B"].map(|code| {
            (
                code,
                Section {
                    code: code.into(),
                    course: code.into(),
                    faculty: vec!["Ada".into(), "Ben".into()],
                    ..Default::default()
                },
            )
        }));
        let mut values = vec![Value::ConflictGroup(ConflictGroup {
            courses: vec!["A".into(), "B".into()],
            priority: 1,
            ..Default::default()
        })];
        values.extend(owned("A.1"));
        values.extend(owned("B.1"));
        let faculty = BTreeSet::from(["Ada", "Ben"]);
        values.extend(courses(["A", "B"]));
        for (name, expected) in [("Ada", 0), ("Ben", 1)] {
            let Value::Meeting(m) = &mut values[1] else { panic!() };
            m.overlaps.push(FacultyOverlap { faculty: name.into(), other: "B.1".into(), reason: "approved".into() });
            m.effects.push(FacultyEffect { faculty: name.into(), skip_preferences: true, ..Default::default() });
            let meetings = Meetings::new(&values, &sections, &faculty).unwrap();
            assert_eq!(prepare_conflicts(&values, &sections, &meetings).unwrap().0[&("A.1", "B.1")], expected);
        }
        let Value::Meeting(m) = &mut values[3] else { panic!() };
        m.overlaps.push(FacultyOverlap { faculty: "Ada".into(), other: "A.1".into(), reason: "duplicate".into() });
        assert!(Meetings::new(&values, &sections, &faculty).is_err());
    }

    #[test]
    fn student_choices_reduce_only_their_program_and_require_soft_priority() {
        let sections = BTreeMap::from(
            ["A-01", "B-01", "C-01"]
                .map(|code| (code, Section { code: code.into(), course: code[..1].into(), ..Default::default() })),
        );
        let mut group = StudentGroup {
            name: "Core".into(),
            department: "D".into(),
            program: "P".into(),
            enabled: true,
            requirements: vec![
                StudentRequirement { courses: vec!["A".into(), "B".into()] },
                StudentRequirement { courses: vec!["C".into()] },
            ],
            ..Default::default()
        };
        for priority in [None, Some(0), Some(10)] {
            group.priority = priority;
            assert!(canonical(Record { value: Some(Value::StudentGroup(group.clone())) }).is_err());
        }
        group.priority = Some(3);
        let conflicts = |group: StudentGroup, program: &str, priority| {
            let mut values = vec![
                Value::StudentGroup(group),
                Value::ConflictGroup(ConflictGroup {
                    name: "Core".into(),
                    department: "D".into(),
                    program: program.into(),
                    priority,
                    courses: vec!["A".into(), "B".into()],
                    ..Default::default()
                }),
            ];
            for code in ["A-01.1", "B-01.1", "C-01.1"] {
                values.extend(owned(code));
            }
            values.extend(courses(["A", "B", "C"]));
            let meetings = Meetings::new(&values, &sections, &BTreeSet::new()).unwrap();
            prepare_conflicts(&values, &sections, &meetings)
                .unwrap()
                .0
                .into_iter()
                .map(|((a, b), p)| (format!("{a}/{b}"), p))
                .collect::<Vec<_>>()
        };
        assert_eq!(conflicts(group.clone(), "P", 2), vec![("A-01.1/C-01.1".into(), 3), ("B-01.1/C-01.1".into(), 3)]);
        assert_eq!(conflicts(group.clone(), "Q", 2)[0], ("A-01.1/B-01.1".into(), 2));
        assert_eq!(conflicts(group.clone(), "P", 0)[0], ("A-01.1/B-01.1".into(), 0));
        group.enabled = false;
        assert_eq!(conflicts(group, "P", 2), vec![("A-01.1/B-01.1".into(), 2)]);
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
        let mut values = vec![
            group("boost", &["A", "B", "C"], 1, None, &[]),
            group("reduce", &[], 0, Some(2), &["boost"]),
            Value::Course(Course { code: "A".into(), prerequisites: vec!["C".into()], ..Course::default() }),
            Value::Course(Course { code: "C".into(), ..Course::default() }),
        ];
        values.extend(courses(["B"]));
        for code in ["A-01.1", "B-01.1", "C-01.1", "C-02.1"] {
            values.extend(owned(code));
        }
        assert_eq!(
            prepare_conflicts(&values, &sections, &Meetings::new(&values, &sections, &BTreeSet::new()).unwrap())
                .unwrap()
                .0,
            BTreeMap::from([(("A-01.1", "B-01.1"), 7), (("B-01.1", "C-01.1"), 7), (("B-01.1", "C-02.1"), 7),])
        );
    }
}
