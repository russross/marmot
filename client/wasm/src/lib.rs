//! Verified browser snapshot and incremental reconciliation.
use marmot::merkle::{Hash, NodeView, Tree};
use prost::Message;
use serde::Serialize;
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;

// The shared protocol also defines server and solver messages unused here.
#[allow(dead_code)]
mod wire {
    include!(concat!(env!("OUT_DIR"), "/marmot.sync.v1.rs"));
}
use wire::{CommitRequest, NodeRequest, Nodes, Path, Record, Root, Snapshot, node, record};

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
struct Delta {
    path: Vec<String>,
    before: Option<record::Value>,
    after: Option<record::Value>,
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
pub fn encode_commit(term: String, operation_id: &[u8], changes: &str) -> Result<Vec<u8>> {
    let changes = serde_json::from_str(changes).map_err(display)?;
    Ok(CommitRequest { operation_id: operation_id.to_vec(), term, changes, solve_metadata: None, score_review: None }.encode_to_vec())
}

#[wasm_bindgen]
pub fn decode_root(bytes: &[u8]) -> Result<String> {
    let root = Root::decode(bytes).map_err(display)?;
    Ok(root_hash(&root)?.iter().map(|byte| format!("{byte:02x}")).collect())
}
