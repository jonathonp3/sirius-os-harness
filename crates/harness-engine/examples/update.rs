#[tokio::main]
async fn main() {
    match harness_engine::plugins::auto_update().await {
        Ok(report) => println!("{}", report.summary()),
        Err(error) => eprintln!("update failed: {error:#}"),
    }
}
