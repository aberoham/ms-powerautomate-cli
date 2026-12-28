#[tokio::main]
async fn main() {
    std::process::exit(ms_powerautomate_cli::cli::execute().await);
}
