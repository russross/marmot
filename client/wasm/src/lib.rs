//! Verified browser snapshot and incremental reconciliation.
use marmot::authorization::{Action, GrantBook, GrantScope, record_key, scope_resource};
use marmot::input::Input;
use marmot::merkle::{Hash, NodeView, Tree};
use marmot::queries::{Graph, checksum};
use marmot::score::{Penalty, ScoreLevel};
use marmot::solver::{PlacementLogEntry, Schedule, move_section, revert_move};
use marmot::transactions::{
    CommitError, placement_state, preview_commit_with_score_guard, project_draft, propose_move,
};
use marmot::wire::{
    CommitRequest as SharedCommitRequest, Leaf as SharedLeaf, Path as SharedPath, ProposedPlacement as SharedPlacement,
    Record as SharedRecord, Snapshot as SharedSnapshot, record::Value as SharedValue,
};
use prost::Message;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;

// The shared protocol also defines server and solver messages unused here.
#[allow(dead_code)]
mod wire {
    include!(concat!(env!("OUT_DIR"), "/marmot.sync.v1.rs"));
}
use wire::{
    CommitRequest, NodeRequest, Nodes, Path, ReconciledLeaf, ReconciliationReport, Record, Root, Snapshot, node, record,
};

type Key = Vec<Vec<u8>>;
type Leaves = BTreeMap<Key, Vec<u8>>;
type Result<T> = std::result::Result<T, String>;

#[wasm_bindgen]
pub struct Cache {
    root: Hash,
    tree: Tree,
    leaves: Leaves,
    pending: Option<Pending>,
}

struct Pending {
    root: Root,
    queue: Vec<(Key, Hash)>,
    requested: Vec<(Key, Hash)>,
    leaves: Leaves,
}

#[derive(Serialize)]
struct Destination<'a> {
    section: &'a str,
    slot: &'a str,
    room: Option<&'a str>,
    displaced: Vec<&'a str>,
    broken_matches: Vec<&'a str>,
    score_delta: Vec<ScoreLevel>,
}

#[derive(Serialize)]
struct Violation<'a> {
    priority: u8,
    message: String,
    meetings: Vec<&'a str>,
}

#[derive(Serialize)]
struct ScoreReport<'a> {
    levels: &'a [ScoreLevel],
    violations: Vec<Violation<'a>>,
}

#[derive(Serialize)]
struct Delta {
    path: Vec<String>,
    before: Option<record::Value>,
    after: Option<record::Value>,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
enum CommitPreview {
    Accepted {
        score_delta: Option<Vec<i32>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        eligibility_digest: Option<Vec<u8>>,
    },
    Denied {
        #[serde(skip_serializing_if = "Option::is_none")]
        action: Option<&'static str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        resource: Option<String>,
    },
    PersonalScore {
        message: String,
    },
    ProtectedScore {
        priority: usize,
        before: i32,
        after: i32,
    },
    Conflict {
        keys: Vec<String>,
    },
    Invalid {
        message: String,
    },
}

#[wasm_bindgen]
impl Cache {
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: &[u8]) -> Result<Cache> {
        let snapshot = Snapshot::decode(bytes).map_err(display)?;
        let root = root_hash(&snapshot.root.ok_or("missing snapshot root")?)?;
        let mut leaves = Leaves::new();
        for leaf in snapshot.leaves {
            let key = leaf.path.ok_or("missing leaf path")?.keys;
            if leaves.insert(key, leaf.value).is_some() {
                return Err("duplicate leaf path".into());
            }
        }
        let tree = verified_tree(root, &leaves)?;
        Ok(Self { root, tree, leaves, pending: None })
    }

    /// Evaluate a single action on a resource at the last verified root.
    pub fn allows_action(
        &self,
        actor: &str,
        college_admin: bool,
        action: &str,
        key: &str,
        limits: Option<Vec<String>>,
    ) -> Result<bool> {
        let action = Action::from_name(action).ok_or("unknown authorization action")?;
        let mut values = BTreeMap::new();
        let mut state = None;
        let mut term = None;
        for (path, bytes) in &self.leaves {
            if path.first().is_some_and(|head| head.starts_with(b"prepared_")) {
                continue;
            }
            let value = SharedRecord::decode(bytes.as_slice()).map_err(display)?.value.ok_or("missing record")?;
            match value {
                SharedValue::Authorization(value) => state = Some(value),
                SharedValue::Term(value) => {
                    term = Some(value.name.clone());
                    values.insert("term".into(), SharedValue::Term(value));
                }
                _ => {
                    if let Some(key) = record_key(&value) {
                        values.insert(key, value);
                    }
                }
            }
        }
        let term = term.ok_or("missing term")?;
        let book = GrantBook::from_wire(term.clone(), state.ok_or("missing authorization state")?)?
            .with_values(values.values())
            .select_grants(limits.as_deref());
        if action.password() {
            let account = key.strip_prefix("account/").ok_or("expected an account resource key")?;
            return book.allows_account_action(actor, college_admin, action, account);
        }
        let resource = scope_resource(&GrantScope::Resource(key.into()), |key| values.get(key).cloned())?;
        let resource = resource.in_term(&term);
        if book.allows(actor, college_admin, action, resource)? {
            return Ok(true);
        }
        if action == Action::FacultyPreferences {
            let sections = values.keys().filter_map(|key| {
                let selector = key.strip_prefix("section_meeting/")?;
                scope_resource(&GrantScope::Resource(format!("assignment/{selector}")), |key| values.get(key).cloned())
                    .ok()
            });
            return book.allows_personal_preferences(actor, resource, sections);
        }
        Ok(false)
    }

    pub fn preview_transaction(
        &self,
        actor: &str,
        college_admin: bool,
        bytes: &[u8],
        defer_score: bool,
        limits: Option<Vec<String>>,
    ) -> Result<String> {
        let request = SharedCommitRequest::decode(bytes).map_err(display)?;
        let snapshot = self.snapshot();
        let preview = match preview_commit_with_score_guard(
            &snapshot,
            &request,
            actor,
            college_admin,
            !defer_score,
            limits.as_deref(),
        ) {
            Ok(review) => {
                let (score_delta, eligibility_digest) =
                    review.map_or((None, None), |review| (Some(review.expected_delta), review.eligibility_digest));
                CommitPreview::Accepted { score_delta, eligibility_digest }
            }
            Err(CommitError::Forbidden | CommitError::Unauthenticated) => {
                CommitPreview::Denied { action: None, resource: None }
            }
            Err(CommitError::ActionDenied { action, resource }) => {
                CommitPreview::Denied { action: Some(action.name()), resource: Some(resource) }
            }
            Err(CommitError::PersonalScore(message)) => CommitPreview::PersonalScore { message },
            Err(CommitError::ProtectedScore { priority, before, after }) => {
                CommitPreview::ProtectedScore { priority, before, after }
            }
            Err(CommitError::Conflict(keys)) => CommitPreview::Conflict {
                keys: keys.iter().map(|key| String::from_utf8_lossy(key).into_owned()).collect(),
            },
            Err(CommitError::Invalid(message) | CommitError::ScoreReview(message)) => {
                CommitPreview::Invalid { message }
            }
            Err(error) => return Err(format!("{error:?}")),
        };
        serde_json::to_string(&preview).map_err(display)
    }

    fn snapshot(&self) -> SharedSnapshot {
        SharedSnapshot {
            root: None,
            leaves: self
                .leaves
                .iter()
                .map(|(keys, value)| SharedLeaf { path: Some(SharedPath { keys: keys.clone() }), value: value.clone() })
                .collect(),
        }
    }

    fn placement_state(&self, draft: Option<Vec<u8>>) -> Result<(Input, Schedule)> {
        let draft = draft.as_deref().map(SharedCommitRequest::decode).transpose().map_err(display)?;
        placement_state(self.snapshot(), draft.as_ref()).map_err(|error| match error {
            CommitError::Invalid(message) => message,
            other => format!("{other:?}"),
        })
    }

    pub fn draft_entries(&self, draft: &[u8]) -> Result<String> {
        let draft = SharedCommitRequest::decode(draft).map_err(display)?;
        let projected = project_draft(&self.snapshot(), &draft).map_err(|err| format!("{err:?}"))?;
        let mut leaves = Leaves::new();
        for leaf in projected.leaves {
            leaves.insert(leaf.path.ok_or("missing draft path")?.keys, leaf.value);
        }
        differences(&Leaves::new(), &leaves)
    }

    pub fn score_report(&self, draft: Option<Vec<u8>>) -> Result<String> {
        let (input, schedule) = self.placement_state(draft)?;
        let name = |i: usize| input.sections[i].name.as_str();
        let mut violations = Vec::new();
        for (i, activity) in input.sections.iter().enumerate() {
            if !schedule.is_placed(i) {
                violations.push(Violation {
                    priority: 0,
                    message: format!("{} is unplaced", activity.name),
                    meetings: vec![name(i)],
                });
            }
        }
        for penalty in schedule.penalties.iter().flatten() {
            let (priority, message) = penalty.get_score_message(&input, &schedule);
            let meetings = penalty.get_sections(&input).into_iter().map(name).collect();
            violations.push(Violation { priority, message, meetings });
        }
        violations.sort_by_key(|v| v.priority);
        serde_json::to_string(&ScoreReport { levels: &schedule.score.levels, violations }).map_err(display)
    }

    pub fn destinations(&self, section: String, draft: Option<Vec<u8>>) -> Result<String> {
        let (input, mut schedule) = self.placement_state(draft)?;
        let i = input.sections.iter().position(|s| s.name == section).ok_or("unknown scheduling activity")?;
        let activity = &input.sections[i];
        let mut rows = Vec::new();
        let before = schedule.score;
        for slot in &activity.time_slots {
            let time = slot.time_slot;
            let rooms = activity.rooms.iter().map(|r| Some(r.room)).chain(activity.rooms.is_empty().then_some(None));
            for room in rooms {
                let log = move_section(&input, &mut schedule, i, time, &room);
                let displaced = log
                    .moves
                    .iter()
                    .filter_map(|entry| match entry {
                        &PlacementLogEntry::Remove { section: other, .. } if other != i => {
                            Some(input.sections[other].name.as_str())
                        }
                        _ => None,
                    })
                    .collect();
                let broken_matches = log
                    .criteria
                    .iter()
                    .flat_map(|&c| &schedule.penalties[c])
                    .filter_map(|penalty| match penalty {
                        Penalty::AntiConflict { priority: 0, single, .. } => {
                            Some(input.sections[*single].name.as_str())
                        }
                        _ => None,
                    })
                    .collect();
                rows.push(Destination {
                    section: &activity.name,
                    slot: &input.time_slots[time].name,
                    room: room.map(|r| input.rooms[r].name.as_str()),
                    displaced,
                    broken_matches,
                    score_delta: (schedule.score - before).levels.to_vec(),
                });
                revert_move(&input, &mut schedule, &log);
            }
        }
        serde_json::to_string(&rows).map_err(display)
    }

    pub fn propose_move(
        &self,
        section: String,
        slot: Option<String>,
        room: Option<String>,
        draft: Option<Vec<u8>>,
    ) -> Result<String> {
        let draft = draft.as_deref().map(SharedCommitRequest::decode).transpose().map_err(display)?;
        let edits = propose_move(self.snapshot(), draft.as_ref(), SharedPlacement { section, slot, room }).map_err(
            |error| match error {
                CommitError::Invalid(message) => message,
                other => format!("{other:?}"),
            },
        )?;
        let edits: Vec<_> = edits
            .into_iter()
            .map(|edit| wire::ProposedPlacement { section: edit.section, slot: edit.slot, room: edit.room })
            .collect();
        serde_json::to_string(&edits).map_err(display)
    }

    pub fn encode_start_solve(
        &self,
        draft: &[u8],
        worker: String,
        sections: Vec<String>,
        personal: bool,
        settings: &str,
    ) -> Result<Vec<u8>> {
        Ok(wire::StartSolve {
            base: Some(Root { hash: self.root.to_vec() }),
            draft: Some(CommitRequest::decode(draft).map_err(display)?),
            worker,
            sections,
            personal,
            settings: Some(serde_json::from_str(settings).map_err(display)?),
        }
        .encode_to_vec())
    }

    pub fn encode_policy(&self, term: String, operation_id: &[u8], changes: &str) -> Result<Vec<u8>> {
        let leaf = self.leaves.get(&vec![b"authorization".to_vec()]).ok_or("missing authorization state")?;
        let record::Value::Authorization(state) =
            Record::decode(leaf.as_slice()).map_err(display)?.value.ok_or("missing authorization record")?
        else {
            return Err("invalid authorization record".into());
        };
        Ok(wire::PolicyChangeRequest {
            operation_id: operation_id.to_vec(),
            term,
            expected_policy_hash: Sha256::digest(state.encode_to_vec()).to_vec(),
            changes: serde_json::from_str(changes).map_err(display)?,
            expected_result_hash: None,
        }
        .encode_to_vec())
    }

    pub fn entries(&self) -> Result<String> {
        differences(&Leaves::new(), &self.leaves)
    }

    pub fn root(&self) -> String {
        self.root.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    pub fn start(&mut self, bytes: &[u8]) -> Result<bool> {
        let root = Root::decode(bytes).map_err(display)?;
        let hash = root_hash(&root)?;
        self.pending = (hash != self.root).then(|| Pending {
            root,
            queue: vec![(Vec::new(), hash)],
            requested: Vec::new(),
            leaves: Leaves::new(),
        });
        Ok(self.pending.is_some())
    }

    // Reuse verified local subtrees. The child lists from the new root also
    // determine deletions, since unreachable leaves never enter the next tree.
    pub fn request(&mut self) -> Result<Vec<u8>> {
        let pending = self.pending.as_mut().ok_or("no reconciliation in progress")?;
        if !pending.requested.is_empty() {
            return Err("previous request still in flight".into());
        }
        while pending.requested.len() < 128 {
            let Some((path, expected)) = pending.queue.pop() else { break };
            if self.tree.node(&path).is_some_and(|value| value.hash() == expected) {
                pending.leaves.extend(
                    self.leaves
                        .range(path.clone()..)
                        .take_while(|(key, _)| key.starts_with(&path))
                        .map(|(key, value)| (key.clone(), value.clone())),
                );
            } else {
                pending.requested.push((path, expected));
            }
        }
        if pending.requested.is_empty() {
            return Ok(Vec::new());
        }
        Ok(NodeRequest {
            root: Some(pending.root.clone()),
            paths: pending.requested.iter().map(|(keys, _)| Path { keys: keys.clone() }).collect(),
        }
        .encode_to_vec())
    }

    pub fn receive(&mut self, bytes: &[u8]) -> Result<()> {
        let pending = self.pending.as_mut().ok_or("no reconciliation in progress")?;
        let reply = Nodes::decode(bytes).map_err(display)?;
        if reply.nodes.len() != pending.requested.len() {
            return Err("wrong number of snapshot nodes".into());
        }

        // Verify each branch against its parent's advertised hash before
        // following it. Paths and child ordering are part of that contract.
        for (node, (path, expected)) in reply.nodes.into_iter().zip(pending.requested.drain(..)) {
            if node.path.is_none_or(|returned| returned.keys != path) {
                return Err("snapshot node path mismatch".into());
            }
            match node.content {
                Some(node::Content::Leaf(value)) if NodeView::Leaf(&value).hash() == expected => {
                    pending.leaves.insert(path, value);
                }
                Some(node::Content::Branch(branch)) => {
                    let children = branch
                        .children
                        .iter()
                        .map(|child| Ok((child.key.as_slice(), child.hash.as_slice().try_into().map_err(display)?)))
                        .collect::<Result<Vec<_>>>()?;
                    if children.windows(2).any(|pair| pair[0].0 >= pair[1].0)
                        || NodeView::Branch(children.clone()).hash() != expected
                    {
                        return Err("invalid Merkle branch".into());
                    }
                    for (key, hash) in children {
                        let mut child = path.clone();
                        child.push(key.to_vec());
                        pending.queue.push((child, hash));
                    }
                }
                _ => return Err("snapshot node hash mismatch".into()),
            }
        }
        Ok(())
    }

    pub fn finish(&mut self) -> Result<String> {
        let pending = self.pending.take().ok_or("no reconciliation in progress")?;
        if !pending.queue.is_empty() || !pending.requested.is_empty() {
            return Err("incomplete reconciliation".into());
        }
        self.replace_leaves(root_hash(&pending.root)?, pending.leaves)
    }

    pub fn reconciliation_report(
        &self,
        from: &str,
        node_rounds: u32,
        bulk_fallback: bool,
        paths: &str,
    ) -> Result<Vec<u8>> {
        let changes: Vec<(Vec<String>, bool)> = serde_json::from_str(paths).map_err(display)?;
        let hash = (0..from.len())
            .step_by(2)
            .map(|start| {
                from.get(start..start + 2)
                    .ok_or("invalid previous root")
                    .and_then(|byte| u8::from_str_radix(byte, 16).map_err(|_| "invalid previous root"))
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let from = Root { hash };
        root_hash(&from)?;
        Ok(ReconciliationReport {
            from: Some(from),
            to: Some(Root { hash: self.root.to_vec() }),
            node_rounds,
            bulk_fallback,
            changes: changes
                .into_iter()
                .map(|(keys, removed)| ReconciledLeaf {
                    path: Some(Path { keys: keys.into_iter().map(String::into_bytes).collect() }),
                    removed,
                })
                .collect(),
        }
        .encode_to_vec())
    }

    pub fn reload(&mut self, bytes: &[u8]) -> Result<String> {
        let next = Self::new(bytes)?;
        self.pending = None;
        self.replace_leaves(next.root, next.leaves)
    }
}

impl Cache {
    fn replace_leaves(&mut self, root: Hash, leaves: Leaves) -> Result<String> {
        let tree = verified_tree(root, &leaves)?;
        let delta = differences(&self.leaves, &leaves)?;
        (self.root, self.tree, self.leaves) = (root, tree, leaves);
        Ok(delta)
    }
}

fn verified_tree(root: Hash, leaves: &Leaves) -> Result<Tree> {
    let tree = Tree::build(leaves.iter().map(|(key, value)| (key.clone(), value.clone())))?;
    if tree.root() != root {
        return Err("snapshot does not match its root".into());
    }
    Ok(tree)
}

fn differences(before: &Leaves, after: &Leaves) -> Result<String> {
    let mut deltas = BTreeMap::new();
    for (path, value) in before {
        if !after.contains_key(path) {
            deltas.insert(path, (Some(value), None));
        }
    }
    for (path, value) in after {
        let old = before.get(path);
        if old != Some(value) {
            deltas.insert(path, (old, Some(value)));
        }
    }
    let decode = |value: Option<&Vec<u8>>| {
        value
            .map(|bytes| {
                Record::decode(bytes.as_slice())
                    .map_err(display)?
                    .value
                    .ok_or_else(|| String::from("unknown record type"))
            })
            .transpose()
    };
    let deltas = deltas
        .into_iter()
        .map(|(path, (old, new))| {
            Ok(Delta {
                path: path.iter().map(|key| String::from_utf8(key.clone()).map_err(display)).collect::<Result<_>>()?,
                before: decode(old)?,
                after: decode(new)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    serde_json::to_string(&deltas).map_err(display)
}

fn root_hash(root: &Root) -> Result<Hash> {
    root.hash.as_slice().try_into().map_err(display)
}

fn display(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Encode the exact typed change set captured by the editing session.
#[wasm_bindgen]
pub fn encode_login(account: String, password: String) -> Vec<u8> {
    wire::LoginRequest { account, password }.encode_to_vec()
}

#[wasm_bindgen]
pub fn decode_session(bytes: &[u8]) -> Result<Vec<u8>> {
    let token = wire::LoginSession::decode(bytes).map_err(display)?.token;
    if token.len() != 32 {
        return Err("invalid login session token".into());
    }
    Ok(token)
}

#[wasm_bindgen]
pub fn decode_identity(bytes: &[u8], expected_root: &str) -> Result<Option<String>> {
    let identity = wire::SessionIdentity::decode(bytes).map_err(display)?;
    let root = identity.root.ok_or("missing identity root")?;
    let root = decode_root(&root.encode_to_vec())?;
    Ok((root == expected_root).then_some(identity.account))
}

#[wasm_bindgen]
pub fn encode_set_password(
    token: &[u8],
    acting_as_college_admin: bool,
    account: String,
    password: Option<String>,
) -> Vec<u8> {
    wire::SetPasswordRequest { token: token.to_vec(), acting_as_college_admin, account, password }.encode_to_vec()
}

#[wasm_bindgen]
pub fn encode_commit(
    term: String,
    operation_id: &[u8],
    changes: &str,
    expected_delta: Option<Vec<i32>>,
    eligibility_digest: Option<Vec<u8>>,
    solve_metadata: Option<Vec<u8>>,
) -> Result<Vec<u8>> {
    let changes = serde_json::from_str(changes).map_err(display)?;
    Ok(CommitRequest {
        operation_id: operation_id.to_vec(),
        term,
        changes,
        solve_metadata: solve_metadata.as_deref().map(wire::SolveMetadata::decode).transpose().map_err(display)?,
        score_review: expected_delta.map(|expected_delta| wire::ScoreReview { expected_delta, eligibility_digest }),
    }
    .encode_to_vec())
}

#[wasm_bindgen]
pub fn bind_policy_review(request: &[u8], result: &[u8]) -> Result<Vec<u8>> {
    let mut request = wire::PolicyChangeRequest::decode(request).map_err(display)?;
    let state = wire::AuthorizationState::decode(result).map_err(display)?;
    request.expected_result_hash = Some(Sha256::digest(state.encode_to_vec()).to_vec());
    Ok(request.encode_to_vec())
}

#[wasm_bindgen]
pub fn decode_policy_review(result: &[u8]) -> Result<String> {
    serde_json::to_string(&wire::AuthorizationState::decode(result).map_err(display)?).map_err(display)
}

#[wasm_bindgen]
pub fn decode_solve_id(bytes: &[u8]) -> Result<String> {
    Ok(wire::SolveId::decode(bytes).map_err(display)?.id)
}

#[wasm_bindgen]
pub fn encode_solve_id(id: String) -> Vec<u8> {
    wire::SolveId { id }.encode_to_vec()
}

#[wasm_bindgen]
pub fn decode_worker_directory(bytes: &[u8]) -> Result<String> {
    serde_json::to_string(&wire::WorkerDirectory::decode(bytes).map_err(display)?).map_err(display)
}

#[wasm_bindgen]
pub fn decode_solve_status(bytes: &[u8]) -> Result<String> {
    serde_json::to_string(&wire::SolveStatus::decode(bytes).map_err(display)?).map_err(display)
}

#[wasm_bindgen]
pub fn decode_root(bytes: &[u8]) -> Result<String> {
    let root = Root::decode(bytes).map_err(display)?;
    Ok(root_hash(&root)?.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[wasm_bindgen]
pub fn action_names() -> Vec<String> {
    Action::ALL.iter().map(|a| a.name().to_owned()).collect()
}

#[wasm_bindgen]
pub struct QueryGraph(Graph);

#[wasm_bindgen]
impl QueryGraph {
    #[wasm_bindgen(constructor)]
    pub fn new(fields: &str, links: &str, rows: &str) -> Result<QueryGraph> {
        Ok(Self(Graph::new(
            serde_json::from_str(fields).map_err(display)?,
            serde_json::from_str(links).map_err(display)?,
            serde_json::from_str(rows).map_err(display)?,
        )))
    }
    pub fn query(&self, q: &str) -> Result<String> {
        Ok(self.0.query(&serde_json::from_str(q).map_err(display)?)?.to_string())
    }
    pub fn explain(&self, a: &str, e: &str, b: &str) -> Result<String> {
        Ok(self
            .0
            .explain(&serde_json::from_str(a).map_err(display)?, e, &serde_json::from_str(b).map_err(display)?)?
            .to_string())
    }
}

#[wasm_bindgen]
pub fn canonical_digest(domain: &str, payload: &str) -> Result<String> {
    Ok(checksum(domain, serde_json::from_str(payload).map_err(display)?))
}

#[wasm_bindgen]
pub fn encode_proposal(recipient: String, payload: Vec<u8>) -> Vec<u8> {
    wire::DirectedProposal { recipient, payload }.encode_to_vec()
}
#[wasm_bindgen]
pub fn decode_delivery(bytes: &[u8]) -> Result<bool> {
    Ok(wire::Delivery::decode(bytes).map_err(display)?.delivered)
}
#[wasm_bindgen]
pub fn decode_proposal(bytes: &[u8]) -> Result<Vec<u8>> {
    Ok(wire::ProposalEnvelope::decode(bytes).map_err(display)?.payload)
}

#[wasm_bindgen]
pub fn encode_dependent(seconds: u32, grants: Vec<String>) -> Vec<u8> {
    wire::DependentRequest { seconds, grants }.encode_to_vec()
}
#[wasm_bindgen]
pub fn encode_revoke(id: String) -> Vec<u8> {
    wire::DependentId { id }.encode_to_vec()
}
#[wasm_bindgen]
pub fn decode_dependents(bytes: &[u8]) -> Result<String> {
    serde_json::to_string(&wire::DependentList::decode(bytes).map_err(display)?.sessions).map_err(display)
}
#[wasm_bindgen]
pub fn decode_dependent(bytes: &[u8]) -> Result<String> {
    serde_json::to_string(&wire::SessionIdentity::decode(bytes).map_err(display)?.dependent).map_err(display)
}
