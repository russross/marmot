#![cfg(feature = "grpc")]

use marmot::sync::{Published, SyncService};
use marmot::sync_client::SnapshotCache;
use marmot::wire::snapshot_sync_client::SnapshotSyncClient;
use marmot::wire::snapshot_sync_server::{SnapshotSync, SnapshotSyncServer};
use marmot::wire::{Empty, Leaf, NodeRequest, Nodes, Path, ReconciliationReport, Root, Snapshot, node};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_stream::wrappers::TcpListenerStream;
use tonic::transport::Server;
use tonic::{Code, Request, Response, Status};

// Interpose on real snapshot replies to exercise the native client's recovery paths.
#[derive(Default)]
enum Fault {
    #[default]
    None,
    BadLeaf,
    ExpireRoot,
    BadBulk,
}

struct TestSync {
    service: SyncService,
    fault: Arc<Mutex<Fault>>,
    reports: mpsc::UnboundedSender<ReconciliationReport>,
}

#[tonic::async_trait]
impl SnapshotSync for TestSync {
    type WatchRootStream = <SyncService as SnapshotSync>::WatchRootStream;

    async fn watch_root(&self, request: Request<Empty>) -> Result<Response<Self::WatchRootStream>, Status> {
        self.service.watch_root(request).await
    }

    async fn get_root(&self, request: Request<Empty>) -> Result<Response<Root>, Status> {
        self.service.get_root(request).await
    }

    async fn bulk_load(&self, request: Request<Empty>) -> Result<Response<Snapshot>, Status> {
        let mut response = self.service.bulk_load(request).await?;
        if matches!(*self.fault.lock().unwrap(), Fault::BadBulk) {
            response.get_mut().leaves[0].value.push(0);
        }
        Ok(response)
    }

    async fn get_nodes(&self, request: Request<NodeRequest>) -> Result<Response<Nodes>, Status> {
        let mut response = self.service.get_nodes(request).await?;
        match *self.fault.lock().unwrap() {
            Fault::BadLeaf => {
                for node in &mut response.get_mut().nodes {
                    if let Some(node::Content::Leaf(value)) = &mut node.content {
                        value.push(0);
                    }
                }
            }
            Fault::ExpireRoot | Fault::BadBulk => return Err(Status::failed_precondition("snapshot changed")),
            Fault::None => {}
        }
        Ok(response)
    }

    async fn report_reconciliation(&self, request: Request<ReconciliationReport>) -> Result<Response<Empty>, Status> {
        self.reports.send(request.into_inner()).unwrap();
        Err(Status::unavailable("reporting offline"))
    }
}

fn snapshot(entries: &[(&str, u8)]) -> Published {
    Published::new(
        entries
            .iter()
            .map(|&(name, value)| Leaf {
                path: Some(Path { keys: vec![b"faculty".to_vec(), name.as_bytes().to_vec()] }),
                value: vec![value],
            })
            .collect(),
    )
    .unwrap()
}

#[tokio::test]
async fn only_verified_reconciliations_replace_the_cache_and_report_changes() {
    let (publisher, service) = SyncService::new(snapshot(&[("A", 1), ("B", 2), ("C", 3)]));
    let fault = Arc::new(Mutex::new(Fault::None));
    let (reports, mut received) = mpsc::unbounded_channel();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(
        Server::builder()
            .add_service(SnapshotSyncServer::new(TestSync { service, fault: fault.clone(), reports }))
            .serve_with_incoming(TcpListenerStream::new(listener)),
    );
    let mut client = SnapshotSyncClient::connect(endpoint).await.unwrap();
    let mut cache = SnapshotCache::load(&mut client).await.unwrap();
    let initial = cache.snapshot();
    assert!(!cache.reconcile(&mut client).await.unwrap());

    publisher.send_replace(Arc::new(snapshot(&[("B", 4), ("C", 3), ("D/E", 5)])));
    *fault.lock().unwrap() = Fault::BadLeaf;
    assert_eq!(cache.reconcile(&mut client).await.unwrap_err().code(), Code::DataLoss);
    assert_eq!(cache.snapshot(), initial);
    assert!(received.try_recv().is_err());

    *fault.lock().unwrap() = Fault::None;
    assert!(cache.reconcile(&mut client).await.unwrap());
    let updated = cache.snapshot();
    assert_eq!(updated, client.bulk_load(Empty {}).await.unwrap().into_inner());
    let report = received.try_recv().unwrap();
    assert_eq!(report.from, initial.root);
    assert_eq!(report.to, updated.root);
    assert_eq!((report.node_rounds, report.bulk_fallback), (3, false));
    let mut changes = report
        .changes
        .into_iter()
        .map(|change| {
            let path = change.path.unwrap();
            assert_eq!(path.keys.len(), 2);
            (path.keys[1].clone(), change.removed)
        })
        .collect::<Vec<_>>();
    changes.sort();
    assert_eq!(changes, [(b"A".to_vec(), true), (b"B".to_vec(), false), (b"D/E".to_vec(), false)]);

    publisher.send_replace(Arc::new(snapshot(&[("B", 6)])));
    *fault.lock().unwrap() = Fault::BadBulk;
    assert_eq!(cache.reconcile(&mut client).await.unwrap_err().code(), Code::DataLoss);
    assert_eq!(cache.snapshot(), updated);
    assert!(received.try_recv().is_err());
    *fault.lock().unwrap() = Fault::ExpireRoot;
    assert!(cache.reconcile(&mut client).await.unwrap());
    assert_eq!(cache.snapshot(), client.bulk_load(Empty {}).await.unwrap().into_inner());
    let report = received.try_recv().unwrap();
    assert_eq!(report.from, updated.root);
    assert_eq!(report.to, cache.snapshot().root);
    assert_eq!((report.node_rounds, report.bulk_fallback), (1, true));
    server.abort();
}
