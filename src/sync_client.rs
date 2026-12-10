//! Verify bulk snapshots and reconcile divergent Merkle branches over gRPC.
use crate::merkle::{Hash, NodeView, Tree};
use crate::sync::wire::snapshot_sync_client::SnapshotSyncClient;
use crate::sync::wire::{Empty, Leaf, NodeRequest, Path, ReconciledLeaf, ReconciliationReport, Root, Snapshot, node};
use std::collections::BTreeMap;
use tonic::transport::Channel;
use tonic::{Code, Status};

type KeyPath = Vec<Vec<u8>>;

pub struct SnapshotCache {
    tree: Tree,
    leaves: BTreeMap<KeyPath, Vec<u8>>,
}

impl SnapshotCache {
    pub async fn load(client: &mut SnapshotSyncClient<Channel>) -> Result<Self, Status> {
        let snapshot = client.bulk_load(Empty {}).await?.into_inner();
        let entries = snapshot
            .leaves
            .into_iter()
            .map(|leaf| {
                let path = leaf.path.ok_or_else(|| Status::data_loss("missing leaf path"))?;
                Ok((path.keys, leaf.value))
            })
            .collect::<Result<Vec<_>, Status>>()?;
        let expected = snapshot.root.ok_or_else(|| Status::data_loss("missing snapshot root"))?;
        let tree = Tree::build(entries.iter().cloned()).map_err(Status::data_loss)?;
        if expected.hash != tree.root() {
            return Err(Status::data_loss("bulk snapshot does not match its root"));
        }
        Ok(Self { tree, leaves: entries.into_iter().collect() })
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            root: Some(Root { hash: self.tree.root().to_vec() }),
            leaves: self
                .leaves
                .iter()
                .map(|(keys, value)| Leaf { path: Some(Path { keys: keys.clone() }), value: value.clone() })
                .collect(),
        }
    }

    pub async fn reconcile(&mut self, client: &mut SnapshotSyncClient<Channel>) -> Result<bool, Status> {
        let latest = client.get_root(Empty {}).await?.into_inner();
        if latest.hash == self.tree.root() {
            return Ok(false);
        }

        // Keep the old cache until every changed branch has been verified.
        // If the server advances mid-read, bulk load a consistent snapshot.
        let mut node_rounds = 0;
        let (next, bulk_fallback) = match self.fetch_changed(client, latest, &mut node_rounds).await {
            Ok(next) => (next, false),
            Err(error) if error.code() == Code::FailedPrecondition => (Self::load(client).await?, true),
            Err(error) => return Err(error),
        };
        let changed = self.tree.root() != next.tree.root();
        let changes = self
            .leaves
            .keys()
            .filter(|key| !next.leaves.contains_key(*key))
            .map(|keys| ReconciledLeaf { path: Some(Path { keys: keys.clone() }), removed: true })
            .chain(
                next.leaves
                    .iter()
                    .filter(|(key, value)| self.leaves.get(*key) != Some(*value))
                    .map(|(keys, _)| ReconciledLeaf { path: Some(Path { keys: keys.clone() }), removed: false }),
            )
            .collect();
        let report = ReconciliationReport {
            from: Some(Root { hash: self.tree.root().to_vec() }),
            to: Some(Root { hash: next.tree.root().to_vec() }),
            node_rounds,
            bulk_fallback,
            changes,
        };
        *self = next;
        let mut request = tonic::Request::new(report);
        request.set_timeout(std::time::Duration::from_secs(2));
        let _ = client.report_reconciliation(request).await;
        Ok(changed)
    }

    async fn fetch_changed(
        &self,
        client: &mut SnapshotSyncClient<Channel>,
        root: Root,
        node_rounds: &mut u32,
    ) -> Result<Self, Status> {
        let mut leaves = BTreeMap::new();
        let mut pending = vec![(KeyPath::new(), hash_bytes(&root.hash)?)];
        while !pending.is_empty() {
            let batch = pending.split_off(pending.len().saturating_sub(128));
            let mut requested = Vec::new();
            for (path, expected) in batch {
                if self.tree.node(&path).is_some_and(|node| node.hash() == expected) {
                    leaves.extend(
                        self.leaves
                            .range(path.clone()..)
                            .take_while(|(key, _)| key.starts_with(&path))
                            .map(|(key, value)| (key.clone(), value.clone())),
                    );
                } else {
                    requested.push((path, expected));
                }
            }
            if requested.is_empty() {
                continue;
            }
            *node_rounds += 1;
            let reply = client
                .get_nodes(NodeRequest {
                    root: Some(root.clone()),
                    paths: requested.iter().map(|(keys, _)| Path { keys: keys.clone() }).collect(),
                })
                .await?
                .into_inner();
            if reply.nodes.len() != requested.len() {
                return Err(Status::data_loss("wrong number of snapshot nodes"));
            }

            // Authoritative child lists determine which descendants exist.
            // A deleted child is never copied from the old cache.
            for (node, (path, expected)) in reply.nodes.into_iter().zip(requested) {
                if node.path.is_none_or(|returned| returned.keys != path) {
                    return Err(Status::data_loss("snapshot node path mismatch"));
                }
                match node.content {
                    Some(node::Content::Leaf(value)) if NodeView::Leaf(&value).hash() == expected => {
                        leaves.insert(path, value);
                    }
                    Some(node::Content::Branch(branch)) => {
                        let children = branch
                            .children
                            .iter()
                            .map(|child| Ok((child.key.as_slice(), hash_bytes(&child.hash)?)))
                            .collect::<Result<Vec<_>, Status>>()?;
                        if children.windows(2).any(|pair| pair[0].0 >= pair[1].0)
                            || NodeView::Branch(children.clone()).hash() != expected
                        {
                            return Err(Status::data_loss("invalid Merkle branch"));
                        }
                        for (key, hash) in children {
                            let mut child = path.clone();
                            child.push(key.to_vec());
                            pending.push((child, hash));
                        }
                    }
                    _ => return Err(Status::data_loss("snapshot node hash mismatch")),
                }
            }
        }
        let tree =
            Tree::build(leaves.iter().map(|(key, value)| (key.clone(), value.clone()))).map_err(Status::data_loss)?;
        if root.hash != tree.root() {
            return Err(Status::data_loss("reconciled snapshot does not match its root"));
        }
        Ok(Self { tree, leaves })
    }
}

fn hash_bytes(bytes: &[u8]) -> Result<Hash, Status> {
    bytes.try_into().map_err(|_| Status::data_loss("invalid SHA-256 hash length"))
}
