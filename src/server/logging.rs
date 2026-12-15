//! Process logs for the server. The service manager supplies timestamps and app identity.
use crate::published::Published;
use crate::transactions::{Records, decode};
use crate::wire::record::Value;
use crate::wire::{Assignment, Leaf, PlacementScore};
use prost_reflect::{DescriptorPool, DynamicMessage, Value as FieldValue};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{Arguments, Write};
use std::sync::LazyLock;
use tonic::Status;

pub(crate) static DEBUG: LazyLock<bool> =
    LazyLock::new(|| std::env::var("MARMOT_LOG").is_ok_and(|level| level.eq_ignore_ascii_case("debug")));

thread_local! {
    static OPERATION: RefCell<String> = const { RefCell::new(String::new()) };
}

pub(crate) fn authorization(arguments: Arguments<'_>) {
    OPERATION.with_borrow(|operation| eprintln!("authorization operation={operation} {arguments}"));
}

static DESCRIPTORS: LazyLock<DescriptorPool> = LazyLock::new(|| {
    DescriptorPool::decode(include_bytes!(concat!(env!("OUT_DIR"), "/sync.bin")).as_slice())
        .expect("snapshot descriptors")
});

pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(output, "{byte:02x}").expect("in-memory formatting");
    }
    output
}

pub(super) struct TransactionLog {
    kind: &'static str,
    operation: String,
    term: String,
    role: &'static str,
    pub(super) actor: RefCell<Option<String>>,
    pub(super) preconditions: Cell<bool>,
    pub(super) authorized: Cell<bool>,
    pub(super) requested: BTreeSet<String>,
    pub(super) effects: RefCell<Effects>,
}

impl TransactionLog {
    pub(super) fn new(kind: &'static str, operation: &[u8], term: &str, admin: bool) -> Self {
        Self {
            kind,
            operation: hex(operation),
            term: term.to_owned(),
            role: if admin { "college-admin" } else { "account" },
            actor: RefCell::new(None),
            preconditions: Cell::new(false),
            authorized: Cell::new(false),
            requested: BTreeSet::new(),
            effects: RefCell::default(),
        }
    }

    pub(super) fn scope<T>(&self, run: impl FnOnce() -> T) -> T {
        if !*DEBUG {
            return run();
        }
        struct Restore(String);
        impl Drop for Restore {
            fn drop(&mut self) {
                OPERATION.replace(std::mem::take(&mut self.0));
            }
        }
        let _restore = Restore(OPERATION.replace(self.operation.clone()));
        run()
    }

    pub(super) fn finish(&self, result: &Result<crate::wire::Root, Status>) {
        let accepted = result.is_ok();
        let replay = accepted && !self.preconditions.get();
        let error = result.as_ref().err();
        let preconditions = match (replay, self.preconditions.get(), error.map(Status::code)) {
            (true, _, _) => "receipt",
            (_, _, Some(tonic::Code::Aborted)) => "failed",
            (_, true, _) => "met",
            _ => "not reached",
        };
        let authorized = match (replay, self.authorized.get(), error.map(Status::code)) {
            (true, _, _) => "receipt",
            (_, true, _) => "yes",
            (_, _, Some(tonic::Code::PermissionDenied | tonic::Code::Unauthenticated)) => "denied",
            _ => "not completed",
        };
        let actor = self.actor.borrow();
        let role = if actor.is_some() { self.role } else { "unresolved" };
        let effects = self.effects.borrow();
        let kinds = accepted.then_some(&effects.kinds);
        let placement = if accepted { effects.placement.as_deref().unwrap_or("none") } else { "none" };
        let root = result.as_ref().ok().map(|root| hex(&root.hash));
        eprintln!(
            "transaction kind={} operation={} term={:?} actor={:?} role={role} preconditions={preconditions} authorized={authorized} outcome={} requested={:?} changed={kinds:?} root={root:?} placement=({placement}) error={:?}",
            self.kind,
            self.operation,
            self.term,
            actor.as_deref(),
            if replay {
                "replayed"
            } else if accepted {
                "applied"
            } else {
                "rejected"
            },
            self.requested,
            error.map(Status::message),
        );
        if accepted && *DEBUG {
            for change in &effects.details {
                eprintln!("transaction operation={} {change}", self.operation);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Effects {
    pub(super) kinds: BTreeSet<String>,
    details: Vec<String>,
    placement: Option<String>,
}

pub(super) fn kind(key: &[u8]) -> String {
    String::from_utf8_lossy(key.split(|&byte| byte == b'/').next().unwrap_or(key)).into_owned()
}

impl Effects {
    pub(super) fn collect(
        base: &Records,
        records: &Records,
        previous: &Published,
        next: &Published,
        renames: &[(String, String)],
    ) -> Self {
        let mut result = Self::default();
        let mut change = |key: &[u8], before: Option<&[u8]>, after: Option<&[u8]>| {
            if before == after {
                return;
            }
            let category = kind(key);
            if *DEBUG && !matches!(category.as_str(), "assignment" | "placement" | "solve_metadata") {
                result.details.push(format!("object={:?} {}", String::from_utf8_lossy(key), field_diff(before, after)));
            }
            result.kinds.insert(category);
        };
        for (key, value) in base {
            change(key, Some(value), records.get(key).map(Vec::as_slice));
        }
        for (key, value) in records.iter().filter(|(key, _)| !base.contains_key(*key)) {
            change(key, None, Some(value));
        }
        change(b"authorization", top_leaf(previous, b"authorization"), top_leaf(next, b"authorization"));

        let (before, old_score) = placement(previous);
        let (after, new_score) = placement(next);
        let renamed: BTreeMap<_, _> = renames.iter().map(|(old, new)| (old.as_str(), new.as_str())).collect();
        let renamed_name = |prefix: &str, name: &str| {
            renamed
                .get(format!("{prefix}/{name}").as_str())
                .and_then(|key| key.strip_prefix(prefix))
                .and_then(|key| key.strip_prefix('/'))
        };
        let before: BTreeMap<_, _> = before
            .iter()
            .map(|(code, assignment)| (renamed_name("section", code).unwrap_or(code), assignment))
            .collect();
        let mut moved = BTreeSet::new();
        let mut departments = BTreeSet::new();
        let mut displaced = Vec::new();
        for code in before.keys().copied().chain(after.keys().map(String::as_str)) {
            let old = before.get(code);
            let new = after.get(code);
            let old_location = old.map(|(_, a)| {
                (
                    renamed_name("slot", &a.slot).unwrap_or(&a.slot),
                    a.room.as_deref().map(|room| renamed_name("room", room).unwrap_or(room)),
                )
            });
            let new_location = new.map(|(_, a)| (a.slot.as_str(), a.room.as_deref()));
            if old_location == new_location || !moved.insert(code) {
                continue;
            }
            departments.extend(old.map(|(department, _)| department));
            departments.extend(new.map(|(department, _)| department));
            if old.is_some() && new.is_none() {
                displaced.push(code);
            }
        }
        let score_delta: Vec<_> = old_score
            .iter()
            .zip(&new_score)
            .flat_map(|(old, new)| {
                old.levels
                    .iter()
                    .zip(&new.levels)
                    .enumerate()
                    .filter_map(|(priority, (&old, &new))| (old != new).then_some((priority, old, new)))
            })
            .collect();
        if !moved.is_empty()
            || !score_delta.is_empty()
            || old_score.is_some() != new_score.is_some()
            || result.kinds.iter().any(|kind| matches!(kind.as_str(), "placement" | "assignment" | "solve_metadata"))
        {
            result.placement = Some(format!(
                "departments={departments:?} sections_moved={} displaced={displaced:?} active_before={} active_after={} score_changes(priority,before,after)={score_delta:?} {}",
                moved.len(),
                old_score.is_some(),
                new_score.is_some(),
                if old_score.is_some() != new_score.is_some() {
                    let score = old_score.or(new_score).expect("one active score");
                    format!("active_score={:?}", score.levels)
                } else {
                    String::new()
                },
            ));
        }
        result
    }
}

fn top_leaf<'a>(published: &'a Published, key: &[u8]) -> Option<&'a [u8]> {
    published
        .snapshot()
        .leaves
        .iter()
        .find(|leaf| leaf.path.as_ref().is_some_and(|path| path.keys.len() == 1 && path.keys[0] == key))
        .map(|leaf| leaf.value.as_slice())
}

fn placement(published: &Published) -> (BTreeMap<String, (String, Assignment)>, Option<PlacementScore>) {
    let mut departments = BTreeMap::new();
    let mut assignments = BTreeMap::new();
    let mut score = None;
    for Leaf { path, value } in &published.snapshot().leaves {
        let Some(kind) = path.as_ref().and_then(|path| path.keys.first()) else { continue };
        match kind.as_slice() {
            b"prepared_meeting" => {
                if let Ok(Value::PreparedMeeting(section)) = decode(value) {
                    departments.insert(section.code, section.department);
                }
            }
            b"assignment" => {
                if let Ok(Value::Assignment(assignment)) = decode(value) {
                    assignments.insert(assignment.section.clone(), assignment);
                }
            }
            b"prepared_placement_score" => {
                if let Ok(Value::PlacementScore(current)) = decode(value) {
                    score = Some(current);
                }
            }
            _ => {}
        }
    }
    if let Some(current) = &score {
        for section in &current.unplaced {
            assignments.remove(section);
        }
    }
    let assignments = assignments
        .into_iter()
        .filter_map(|(code, assignment)| {
            let department = departments.remove(&code)?;
            Some((code, (department, assignment)))
        })
        .collect();
    (assignments, score)
}

fn field_diff(before: Option<&[u8]>, after: Option<&[u8]>) -> String {
    let descriptor = DESCRIPTORS.get_message_by_name("marmot.sync.v1.Record").expect("record descriptor");
    let fields = |bytes: Option<&[u8]>| {
        bytes
            .and_then(|bytes| DynamicMessage::decode(descriptor.clone(), bytes).ok())
            .and_then(|record| {
                record.fields().find_map(|(_, value)| match value {
                    FieldValue::Message(message) => Some(
                        message
                            .fields()
                            .map(|(field, value)| (field.name().to_owned(), value.clone()))
                            .collect::<BTreeMap<_, _>>(),
                    ),
                    _ => None,
                })
            })
            .unwrap_or_default()
    };
    let old = fields(before);
    let new = fields(after);
    let differences: Vec<_> = old
        .keys()
        .chain(new.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter_map(|key| {
            let (before, after) = (old.get(key), new.get(key));
            (before != after).then(|| {
                let display =
                    |value: Option<&FieldValue>| value.map_or_else(|| "<unset>".to_owned(), ToString::to_string);
                format!("{key}: {} -> {}", display(before), display(after))
            })
        })
        .collect();
    format!(
        "operation={} fields=[{}]",
        if before.is_none() {
            "create"
        } else if after.is_none() {
            "delete"
        } else {
            "update"
        },
        differences.join(", ")
    )
}

pub(super) fn startup(path: &std::path::Path, records: &Records, published: &Published) {
    let term = records.get(b"term".as_slice()).and_then(|bytes| match decode(bytes).ok()? {
        Value::Term(term) => Some(term.name),
        _ => None,
    });
    let mut counts = BTreeMap::new();
    for key in records.keys() {
        *counts.entry(kind(key)).or_insert(0usize) += 1;
    }
    let diagnostics = published
        .snapshot()
        .leaves
        .iter()
        .filter(|leaf| leaf.path.as_ref().and_then(|path| path.keys.first()).is_some_and(|key| key == b"diagnostic"))
        .count();
    let (placements, score) = placement(published);
    eprintln!(
        "dataset loaded database={path:?} term={term:?} records={counts:?} root={} leaves={} diagnostics={diagnostics} assigned={} unplaced={:?} score={:?}",
        hex(&published.root().hash),
        published.snapshot().leaves.len(),
        placements.len(),
        score.as_ref().map(|score| score.unplaced.len()),
        score.map(|score| score.levels),
    );
}
