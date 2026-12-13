//! gRPC access to the current published snapshot.
use crate::merkle::NodeView;
#[cfg(feature = "server")]
use crate::server::logging::{DEBUG, hex};
#[cfg(feature = "server")]
use prost::Message;
#[cfg(feature = "server")]
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::watch;
use tokio_stream::{Stream, StreamExt, wrappers::WatchStream};
use tonic::{Request, Response, Status};

pub use crate::wire;

use wire::snapshot_sync_server::SnapshotSync;
use wire::{Branch, Child, Empty, Node, NodeRequest, Nodes, ReconciliationReport, Root, Snapshot, node};

pub use crate::published::Published;

pub struct SyncService {
    current: watch::Receiver<Arc<Published>>,
}

impl SyncService {
    pub fn new(initial: Published) -> (watch::Sender<Arc<Published>>, Self) {
        let (publisher, current) = watch::channel(Arc::new(initial));
        (publisher, Self { current })
    }
}

#[cfg(feature = "server")]
fn peer_ip<T>(request: &Request<T>) -> Option<IpAddr> {
    let peer = request.remote_addr()?.ip();
    let mut addresses = request.metadata().get_all("x-forwarded-for").iter();
    if peer.is_loopback()
        && let Some(forwarded) = addresses.next()
        && addresses.next().is_none()
        && let Ok(forwarded) = forwarded.to_str()
        && let Ok(ip) = forwarded.parse()
    {
        return Some(ip);
    }
    Some(peer)
}

#[tonic::async_trait]
impl SnapshotSync for SyncService {
    async fn bulk_load(&self, _request: Request<Empty>) -> Result<Response<Snapshot>, Status> {
        let current = Arc::clone(&self.current.borrow());
        let snapshot = current.snapshot();
        #[cfg(feature = "server")]
        eprintln!(
            "snapshot bulk download peer={:?} root={} leaves={} bytes={}",
            peer_ip(&_request),
            hex(current.tree.root().as_ref()),
            snapshot.leaves.len(),
            snapshot.encoded_len()
        );
        Ok(Response::new(snapshot.clone()))
    }

    async fn get_root(&self, _: Request<Empty>) -> Result<Response<Root>, Status> {
        Ok(Response::new(self.current.borrow().root()))
    }

    async fn get_nodes(&self, request: Request<NodeRequest>) -> Result<Response<Nodes>, Status> {
        #[cfg(feature = "server")]
        let peer = peer_ip(&request);
        let request = request.into_inner();
        let root = request.root.ok_or_else(|| Status::invalid_argument("missing snapshot root"))?;
        let published = Arc::clone(&self.current.borrow());
        if root.hash != published.tree.root() {
            #[cfg(feature = "server")]
            eprintln!("snapshot node round peer={peer:?} root={} outcome=stale", hex(&root.hash));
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
        #[cfg(feature = "server")]
        eprintln!("snapshot node round peer={peer:?} root={} nodes={} outcome=served", hex(&root.hash), nodes.len());
        Ok(Response::new(Nodes { nodes }))
    }

    async fn report_reconciliation(&self, _request: Request<ReconciliationReport>) -> Result<Response<Empty>, Status> {
        #[cfg(feature = "server")]
        {
            let peer = peer_ip(&_request);
            let report = _request.into_inner();
            let from = report
                .from
                .filter(|root| root.hash.len() == 32)
                .ok_or_else(|| Status::invalid_argument("invalid previous root"))?;
            let to = report
                .to
                .filter(|root| root.hash.len() == 32)
                .ok_or_else(|| Status::invalid_argument("invalid reconciled root"))?;
            let from = hex(&from.hash);
            let to = hex(&to.hash);
            let rounds = u64::from(report.node_rounds) + 1 + u64::from(report.bulk_fallback);
            eprintln!(
                "snapshot reconciliation reported peer={peer:?} from={from} to={to} rounds={rounds} node_rounds={} bulk_fallback={} leaves_updated={}",
                report.node_rounds,
                report.bulk_fallback,
                report.changes.len(),
            );
            if *DEBUG {
                for change in report.changes {
                    if let Some(path) = change.path {
                        let keys: Vec<_> = path.keys.iter().map(|key| String::from_utf8_lossy(key)).collect();
                        eprintln!(
                            "snapshot reconciliation peer={peer:?} to={to} removed={} path={keys:?}",
                            change.removed
                        );
                    }
                }
            }
        }
        Ok(Response::new(Empty {}))
    }

    type WatchRootStream = Pin<Box<dyn Stream<Item = Result<Root, Status>> + Send>>;

    async fn watch_root(&self, _request: Request<Empty>) -> Result<Response<Self::WatchRootStream>, Status> {
        #[cfg(feature = "server")]
        eprintln!(
            "snapshot client attached peer={:?} root={}",
            peer_ip(&_request),
            hex(&self.current.borrow().root().hash)
        );
        // A watch is a hint stream. It begins at the current root and can
        // coalesce intermediate changes when the receiver is behind.
        let roots = WatchStream::new(self.current.clone()).map(|published| Ok(published.root()));
        Ok(Response::new(Box::pin(roots)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Leaf;
    use tonic::Code;
    #[cfg(feature = "server")]
    use tonic::transport::server::TcpConnectInfo;
    use wire::Path;

    #[cfg(feature = "server")]
    #[test]
    fn snapshot_logs_accept_one_forwarded_ip_only_from_loopback() {
        let mut request = Request::new(Empty {});
        let header = "x-forwarded-for";
        let local = "127.0.0.1".parse::<IpAddr>().unwrap();
        let remote = "192.0.2.50".parse::<IpAddr>().unwrap();
        let forwarded = "2001:db8::1".parse::<IpAddr>().unwrap();
        let connection = |ip| TcpConnectInfo { local_addr: None, remote_addr: Some((ip, 443).into()) };
        request.metadata_mut().insert(header, "2001:db8::1".parse().unwrap());
        assert_eq!(peer_ip(&request), None);
        request.extensions_mut().insert(connection(remote));
        assert_eq!(peer_ip(&request), Some(remote));
        request.extensions_mut().insert(connection(local));
        assert_eq!(peer_ip(&request), Some(forwarded));
        request.metadata_mut().append(header, "192.0.2.2".parse().unwrap());
        assert_eq!(peer_ip(&request), Some(local));
        for invalid in ["unknown", "192.0.2.2, 192.0.2.3", "192.0.2.1:443"] {
            request.metadata_mut().insert(header, invalid.parse().unwrap());
            assert_eq!(peer_ip(&request), Some(local));
        }
        request.metadata_mut().remove(header);
        assert_eq!(peer_ip(&request), Some(local));
    }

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
