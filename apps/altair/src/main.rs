use std::path::PathBuf;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("config");
    if std::env::var_os("HARNESS_REGISTRY").is_none() {
        std::env::set_var("HARNESS_REGISTRY", config_dir.join("models.json"));
    }
    if std::env::var_os("HARNESS_PROFILE").is_none() {
        std::env::set_var("HARNESS_PROFILE", "deepseek-chat");
    }
    let ui_dir = std::env::var("ALTAIR_UI_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui"));
    let ui = harness_server::UiAssets::load(ui_dir).await?;
    harness_cli::main(ui).await
}
