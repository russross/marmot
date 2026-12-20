use marmot::server::SchedulingService;
use marmot::sync::SyncService;
use marmot::sync::wire::{Term, accounts_server::AccountsServer};
use marmot::sync::wire::{scheduling_server::SchedulingServer, snapshot_sync_server::SnapshotSyncServer};
use marmot::wire::policy_administration_server::PolicyAdministrationServer;
use marmot::wire::proposals_server::ProposalsServer;
use marmot::wire::solver_runs_server::SolverRunsServer;
use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::process::ExitCode;
use std::sync::LazyLock;
use tokio::task::spawn_blocking;
use tonic::transport::Server;
use tonic::{Request, Status};

static RELEASE: LazyLock<String> = LazyLock::new(|| {
    let info: serde_json::Value =
        serde_json::from_str(include_str!("../client/release.json")).expect("release manifest");
    info["release"].as_str().expect("release identifier").to_owned()
});

fn check_release(request: Request<()>) -> Result<Request<()>, Status> {
    let metadata = request.metadata();
    let release = metadata.get("marmot-release");
    if (metadata.contains_key("x-grpc-web") || release.is_some())
        && release.and_then(|v| v.to_str().ok()) != Some(RELEASE.as_str())
    {
        return Err(Status::failed_precondition(format!("Upgrade required: refresh Marmot bundles to {}", *RELEASE)));
    }
    Ok(request)
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

// Use a worker stack for Cedar preparation. On musl the main thread's
// reported stack can be smaller than Cedar's expression evaluation reserve.
async fn open_database(path: &Path) -> Result<(SchedulingService, SyncService), String> {
    let path = path.to_owned();
    spawn_blocking(move || SchedulingService::open(&path))
        .await
        .map_err(|e| format!("database worker failed: {e}"))?
        .map_err(|error| format!("open scheduling database: {error:?}"))
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if matches!(args.as_slice(), [mode] if mode == "--version") {
        print!("{}", include_str!("../client/release.json"));
        return Ok(());
    }
    if let [mode, database] = args.as_slice()
        && mode == "migrate"
    {
        let path = Path::new(database);
        if !path.is_file() || path.metadata()?.len() == 0 {
            return Err("migrate requires an existing nonempty term database".into());
        }
        open_database(path).await?;
        return Ok(());
    }
    if let [mode, database, term, start, end, admin, holidays @ ..] = args.as_slice()
        && mode == "bootstrap"
    {
        let mut password = String::new();
        io::stdin().read_line(&mut password)?;
        let password = password.trim_end_matches(['\r', '\n']);
        let (service, _) = open_database(Path::new(database)).await?;
        service
            .bootstrap(
                Term {
                    name: term.clone(),
                    start_date: start.clone(),
                    end_date: end.clone(),
                    holidays: holidays.to_vec(),
                },
                admin,
                password,
            )
            .map_err(|error| format!("bootstrap scheduling database: {error:?}"))?;
        return Ok(());
    }
    let [database, address] = args.as_slice() else {
        return Err("usage: marmot-server --version or marmot-server migrate DATABASE or marmot-server DATABASE LISTEN_ADDRESS or marmot-server bootstrap DATABASE TERM START END ADMIN [HOLIDAY...] (password on stdin)".into());
    };
    let address: SocketAddr = address.parse()?;
    let (writes, sync) = open_database(Path::new(database)).await?;
    let database = Path::new(database);
    let audit_directory = database.with_extension("audit");
    let auditor = writes.clone();
    let audit = tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(300)).await;
            let auditor = auditor.clone();
            let directory = audit_directory.clone();
            match spawn_blocking(move || auditor.audit(&directory)).await {
                Ok(Ok(false)) => {}
                Ok(Ok(true)) => eprintln!("snapshot audit repaired publication"),
                Ok(Err(error)) => eprintln!("snapshot audit failed: {error:?}"),
                Err(error) => eprintln!("snapshot audit worker failed: {error}"),
            }
        }
    });
    eprintln!("listening on {address}");
    let result = Server::builder()
        .accept_http1(true)
        .layer(tonic_web::GrpcWebLayer::new())
        .layer(tonic::service::interceptor::InterceptorLayer::new(check_release))
        .add_service(ProposalsServer::new(writes.clone()).max_decoding_message_size(530000))
        .add_service(AccountsServer::new(writes.clone()))
        .add_service(PolicyAdministrationServer::new(writes.clone()))
        .add_service(SchedulingServer::new(writes.clone()))
        .add_service(SolverRunsServer::new(writes).max_decoding_message_size(32 * 1024 * 1024))
        .add_service(SnapshotSyncServer::new(sync))
        .serve(address)
        .await;
    audit.abort();
    result?;
    Ok(())
}
