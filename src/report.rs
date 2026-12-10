//! Export verified scheduling data for reporting tools.
use crate::prepared_input::{Error, SolverSnapshot, write_viewer};
use crate::sync_client::SnapshotCache;
use crate::wire::snapshot_sync_client::SnapshotSyncClient;
use prost::Message;
use std::io::{self, Write};
use tonic::transport::{ClientTlsConfig, Endpoint};

pub async fn run() -> Result<(), Error> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [endpoint, mode] = args.as_slice() else {
        return Err("usage: marmot-report SERVER snapshot|viewer".into());
    };
    let mut endpoint = Endpoint::from_shared(endpoint.clone())?;
    if endpoint.uri().scheme_str() == Some("https") {
        endpoint = endpoint.tls_config(ClientTlsConfig::new().with_native_roots())?;
    }
    let mut reader = SnapshotSyncClient::new(endpoint.connect().await?);
    let snapshot = SnapshotCache::load(&mut reader).await?.snapshot();
    match mode.as_str() {
        "snapshot" => io::stdout().lock().write_all(&snapshot.encode_to_vec())?,
        "viewer" => {
            let source = SolverSnapshot::decode(snapshot.clone())?;
            write_viewer(&snapshot, &source, io::stdout().lock())?;
        }
        _ => return Err("expected snapshot or viewer".into()),
    }
    Ok(())
}
