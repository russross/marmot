use marmot::server::SchedulingService;
use marmot::sync::wire::{scheduling_server::SchedulingServer, snapshot_sync_server::SnapshotSyncServer};
use std::net::SocketAddr;
use std::path::Path;
use std::process::ExitCode;
use tonic::transport::Server;

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("marmot-server: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [database, address] = args.as_slice() else {
        return Err("usage: marmot-server DATABASE LISTEN_ADDRESS".into());
    };
    let address: SocketAddr = address.parse()?;
    let (writes, sync) =
        SchedulingService::open(Path::new(database)).map_err(|error| format!("open scheduling database: {error:?}"))?;
    let database = Path::new(database);
    let audit_directory = database.with_extension("audit");
    let auditor = writes.clone();
    let audit = tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(300)).await;
            let auditor = auditor.clone();
            let directory = audit_directory.clone();
            match tokio::task::spawn_blocking(move || auditor.audit(&directory)).await {
                Ok(Ok(_)) => {}
                Ok(Err(error)) => eprintln!("snapshot audit failed: {error:?}"),
                Err(error) => eprintln!("snapshot audit worker failed: {error}"),
            }
        }
    });
    let result = Server::builder()
        .accept_http1(true)
        .layer(tonic_web::GrpcWebLayer::new())
        .add_service(SchedulingServer::new(writes))
        .add_service(SnapshotSyncServer::new(sync))
        .serve(address)
        .await;
    audit.abort();
    result?;
    Ok(())
}
