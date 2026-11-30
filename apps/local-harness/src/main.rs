use std::path::PathBuf;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let ui_dir = std::env::var("HARNESS_UI_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui"));
    let ui = harness_server::UiAssets::load(ui_dir).await?;
    harness_cli::main(ui).await
}
