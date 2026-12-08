#[tokio::main]
async fn main() -> std::process::ExitCode {
    marmot::cli::run().await
}
