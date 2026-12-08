//! gRPC access to the current published snapshot.
use crate::merkle::{NodeView, Tree};
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::watch;
use tokio_stream::{Stream, StreamExt, wrappers::WatchStream};
use tonic::{Request, Response, Status};

pub mod wire {
    tonic::include_proto!("marmot.sync.v1");
}

use wire::snapshot_sync_server::SnapshotSync;
use wire::{Branch, Child, Empty, Leaf, Node, NodeRequest, Nodes, Root, Snapshot, node};

pub struct Published {
    tree: Tree,
    snapshot: Snapshot,
}

impl Published {
    pub fn new(mut leaves: Vec<Leaf>) -> Result<Self, &'static str> {
        // The snapshot and tree are built together, so even a concurrent
        // publication cannot mix values from different revisions in one RPC.
        leaves.sort_by(|first, second| {
            first.path.as_ref().map(|path| &path.keys).cmp(&second.path.as_ref().map(|path| &path.keys))
        });
        let entries = leaves.iter().map(|leaf| {
            leaf.path
                .as_ref()
                .map(|path| (path.keys.clone(), leaf.value.clone()))
                .ok_or("snapshot leaf is missing a path")
        });
        let tree = Tree::build(entries.collect::<Result<Vec<_>, _>>()?)?;
        let root = Some(Root { hash: tree.root().to_vec() });
        Ok(Self { tree, snapshot: Snapshot { root, leaves } })
    }

    pub(crate) fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    pub(crate) fn root(&self) -> Root {
        Root { hash: self.tree.root().to_vec() }
    }
}

pub struct SyncService {
    current: watch::Receiver<Arc<Published>>,
}

impl SyncService {
    pub fn new(initial: Published) -> (watch::Sender<Arc<Published>>, Self) {
        let (publisher, current) = watch::channel(Arc::new(initial));
        (publisher, Self { current })
    }
}

#[tonic::async_trait]
impl SnapshotSync for SyncService {
    async fn bulk_load(&self, _: Request<Empty>) -> Result<Response<Snapshot>, Status> {
        Ok(Response::new(self.current.borrow().snapshot().clone()))
    }

    async fn get_root(&self, _: Request<Empty>) -> Result<Response<Root>, Status> {
        Ok(Response::new(self.current.borrow().root()))
    }

    async fn get_nodes(&self, request: Request<NodeRequest>) -> Result<Response<Nodes>, Status> {
        let request = request.into_inner();
        let root = request.root.ok_or_else(|| Status::invalid_argument("missing snapshot root"))?;
        let published = Arc::clone(&self.current.borrow());
        if root.hash != published.tree.root() {
            return Err(Status::failed_precondition("snapshot changed; fetch the current root"));
        }

        // Branch responses include the entire child list, including the
        // information a reconnecting client needs to detect deletions.
        let mut nodes = Vec::with_capacity(request.paths.len());
        for path in request.paths {
            let view = published.tree.node(&path.keys).ok_or_else(|| Status::not_found("snapshot node not found"))?;
            let content = match view {
                NodeView::Leaf(value) => node::Content::Leaf(value.to_vec()),
                NodeView::Branch(children) => node::Content::Branch(Branch {
                    children: children
                        .into_iter()
                        .map(|(key, hash)| Child { key: key.to_vec(), hash: hash.to_vec() })
                        .collect(),
                }),
            };
            nodes.push(Node { path: Some(path), content: Some(content) });
        }
        Ok(Response::new(Nodes { nodes }))
    }

    type WatchRootStream = Pin<Box<dyn Stream<Item = Result<Root, Status>> + Send>>;

    async fn watch_root(&self, _: Request<Empty>) -> Result<Response<Self::WatchRootStream>, Status> {
        // A watch is a hint stream. It begins at the current root and can
        // coalesce intermediate changes when the receiver is behind.
        let roots = WatchStream::new(self.current.clone()).map(|published| Ok(published.root()));
        Ok(Response::new(Box::pin(roots)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tonic::Code;
    use wire::Path;

    #[test]
    fn bulk_snapshot_order_matches_a_reconciled_cache() {
        let leaf = |key| Leaf { path: Some(wire::Path { keys: vec![vec![key]] }), value: vec![key] };
        let first = Published::new(vec![leaf(2), leaf(1)]).unwrap();
        let second = Published::new(vec![leaf(1), leaf(2)]).unwrap();
        assert_eq!(first.snapshot(), second.snapshot());
    }

    #[tokio::test]
    async fn publication_rejects_requests_for_an_old_root() {
        let (publisher, service) = SyncService::new(Published::new(vec![]).unwrap());
        let root = service.get_root(Request::new(Empty {})).await.unwrap().into_inner();
        let mut stream = service.watch_root(Request::new(Empty {})).await.unwrap().into_inner();
        assert_eq!(stream.next().await.unwrap().unwrap(), root);

        let path = Path { keys: vec![b"term".to_vec()] };
        let leaf = Leaf { path: Some(path.clone()), value: b"Fall".to_vec() };
        publisher.send_replace(Arc::new(Published::new(vec![leaf.clone()]).unwrap()));
        let current = stream.next().await.unwrap().unwrap();
        assert_ne!(current, root);
        let stale = service.get_nodes(Request::new(NodeRequest { root: Some(root), paths: vec![] })).await;
        assert_eq!(stale.unwrap_err().code(), Code::FailedPrecondition);

        let snapshot = service.bulk_load(Request::new(Empty {})).await.unwrap().into_inner();
        assert_eq!(snapshot.root, Some(current.clone()));
        assert_eq!(snapshot.leaves, std::slice::from_ref(&leaf));
        let nodes = service
            .get_nodes(Request::new(NodeRequest { root: Some(current), paths: vec![path] }))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(nodes.nodes[0].content, Some(node::Content::Leaf(leaf.value)));
    }
}
