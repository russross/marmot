#[tokio::main]
async fn main() -> std::process::ExitCode {
    match marmot::report::run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
