//! Bind a submitted optimum prefix to a prepared objective and placement.
use prost::Message;

use crate::merkle::Tree;
use crate::sync::wire::{Assignment, Root, Snapshot, record::Value};
use sha2::{Digest, Sha256};

pub(crate) fn objective_hash(snapshot: &Snapshot) -> Option<Root> {
    let mut entries = Vec::new();
    for leaf in &snapshot.leaves {
        let keys = &leaf.path.as_ref()?.keys;
        let parts: Vec<_> = keys.iter().map(Vec::as_slice).collect();
        match parts.as_slice() {
            [b"prepared", b"placement_score" | b"solve_metadata" | b"preference_report"] => {}
            [b"term"] | [b"rooms" | b"slots", _] | [b"prepared", ..] => {
                entries.push((keys.clone(), leaf.value.clone()));
            }
            [b"diagnostics", ..] => {
                let value = crate::sync::wire::Record::decode(leaf.value.as_slice()).ok()?.value;
                if let Some(Value::Diagnostic(issue)) = value
                    && matches!(
                        issue.code.as_str(),
                        "preference_balancing_deferred" | "missing_shared_day_off_counterpart"
                    )
                {
                    return None;
                }
            }
            _ => {}
        }
    }
    Some(Root { hash: Tree::build(entries).ok()?.root().to_vec() })
}

pub(crate) fn assignment_hash<'a>(assignments: impl IntoIterator<Item = &'a Assignment>) -> Vec<u8> {
    let mut assignments: Vec<_> = assignments.into_iter().collect();
    assignments.sort_unstable_by(|a, b| a.section.cmp(&b.section));
    let mut hash = Sha256::new();
    hash.update(b"marmot solver assignments v1");
    for assignment in assignments {
        let bytes = assignment.encode_to_vec();
        hash.update((bytes.len() as u64).to_be_bytes());
        hash.update(bytes);
    }
    hash.finalize().to_vec()
}
