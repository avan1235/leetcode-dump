#[tokio::main]
async fn main() {
    if let Err(err) = leetcode_dump::cli::run().await {
        eprintln!("{}", console::style(format!("{err:#}")).red().bright());
        std::process::exit(1);
    }
}
