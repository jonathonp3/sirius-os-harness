use std::path::PathBuf;

fn config_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(dir).join("altair");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".config/altair");
    }
    PathBuf::from(".config/altair")
}


#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if std::env::var_os("HARNESS_HIDE_REMOTE_PROVIDERS").is_none() {
        std::env::set_var("HARNESS_HIDE_REMOTE_PROVIDERS", "0");
    }
    if std::env::var_os("HARNESS_HIDE_LOCAL_PROVIDER").is_none() {
        std::env::set_var("HARNESS_HIDE_LOCAL_PROVIDER", "1");
    }
    let root = config_root();
    std::env::set_var("HARNESS_PROVIDER_DIR", &root);
    let profile_file = std::env::var_os("HARNESS_PROFILE_FILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("profile"));
    std::env::set_var("HARNESS_PROFILE_FILE", &profile_file);

    if std::env::var_os("HARNESS_PROFILE").is_none() {
        if let Ok(name) = std::fs::read_to_string(&profile_file) {
            let name = name.trim();
            if !name.is_empty() {
                std::env::set_var("HARNESS_PROFILE", name);
            }
        }
    }
    if std::env::var_os("HARNESS_PROFILE").is_none() {
        std::env::set_var("HARNESS_PROFILE", "deepseek-chat");
    }

    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let installed = PathBuf::from("/usr/share/altair");
    if std::env::var_os("HARNESS_REGISTRY").is_none() {
        let candidates = [
            root.join("models.json"),
            installed.join("models.json"),
            manifest.join("config/models.json"),
        ];
        if let Some(path) = candidates.into_iter().find(|path| path.is_file()) {
            std::env::set_var("HARNESS_REGISTRY", path);
        }
    }

    let needs_ui = std::env::args().any(|arg| arg == "serve");
    let ui = if needs_ui {
        let installed = PathBuf::from("/usr/share/altair");
        let ui_candidates = std::env::var_os("ALTAIR_UI_DIR")
            .map(PathBuf::from)
            .into_iter()
            .chain([installed.join("ui"), manifest.join("ui")])
            .collect::<Vec<_>>();
        let ui_root = ui_candidates.into_iter().find(|path| path.is_dir())
            .ok_or_else(|| anyhow::anyhow!("Altair UI directory not found; set ALTAIR_UI_DIR"))?;
        let ui_dir = if ui_root.join("dist/index.html").is_file() {
            ui_root.join("dist")
        } else {
            ui_root
        };
        harness_server::UiAssets::load(ui_dir).await?
    } else {
        harness_server::UiAssets::empty()
    };
    harness_cli::main(ui).await
}
