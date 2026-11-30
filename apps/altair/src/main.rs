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
    if std::env::var_os("HARNESS_PROVIDER_DIR").is_none() {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."));
        std::env::set_var("HARNESS_PROVIDER_DIR", base.join("altair"));
    }
    if std::env::var_os("HARNESS_RESTART_UNIT").is_none() {
        std::env::set_var("HARNESS_RESTART_UNIT", "altair");
    }
    let ui_root = std::env::var("ALTAIR_UI_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui"));
    let ui_dir = if ui_root.join("dist/index.html").is_file() {
        ui_root.join("dist")
    } else {
        ui_root
    };
    let ui = harness_server::UiAssets::load(ui_dir).await?;
    harness_cli::main(ui).await
}
