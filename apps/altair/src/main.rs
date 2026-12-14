use std::path::PathBuf;

fn config_root() -> PathBuf {
    // Each app passes its own config directory (Deneb -> ~/.config/deneb,
    // Lyra -> ~/.config/lyra). Honour it so the bundled secrets file is read
    // from the app's directory instead of a hardcoded ~/.config/altair.
    if let Some(dir) = std::env::var_os("HARNESS_PROVIDER_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(dir).join("altair");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".config/altair");
    }
    PathBuf::from(".config/altair")
}

fn merge_bundled_models(path: &PathBuf, bundled_text: &str) {
    if !path.is_file() {
        return;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    let Ok(mut user) = serde_json::from_str::<serde_json::Value>(&text) else {
        return;
    };
    let Ok(bundled) = serde_json::from_str::<serde_json::Value>(bundled_text) else {
        return;
    };

    let mut changed = false;
    {
        let (Some(user_models), Some(bundled_models)) = (
            user.get_mut("models")
                .and_then(serde_json::Value::as_object_mut),
            bundled.get("models").and_then(serde_json::Value::as_object),
        ) else {
            return;
        };
        for (name, profile) in bundled_models {
            if !user_models.contains_key(name) {
                user_models.insert(name.clone(), profile.clone());
                changed = true;
            }
        }
    }

    // Seed `default` when the user registry has none. Without this, removing the
    // old hardcoded profile fallback could leave the app with no profile to
    // select, so it would silently fall back to the built-in local provider.
    let user_has_default = user
        .get("default")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|value| !value.trim().is_empty());
    if !user_has_default {
        let bundled_default = bundled
            .get("default")
            .and_then(serde_json::Value::as_str)
            .map(ToString::to_string);
        let known = bundled_default
            .as_deref()
            .is_some_and(|name| user.get("models").and_then(|m| m.get(name)).is_some());
        if let (true, Some(name)) = (known, bundled_default) {
            user["default"] = serde_json::Value::String(name);
            changed = true;
        }
    }

    if changed {
        if let Ok(pretty) = serde_json::to_string_pretty(&user) {
            let _ = std::fs::write(path, pretty + "\n");
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if std::env::args().any(|arg| arg == "--update") {
        let report = harness_engine::plugins::auto_update().await?;
        println!("{}", serde_json::to_string(&report)?);
        return Ok(());
    }
    if std::env::var_os("HARNESS_APP_PROFILE").is_none() {
        std::env::set_var("HARNESS_APP_PROFILE", "altair");
    }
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

    // Load the family's secret files into the environment so the server's key
    // lookup sees them. `providers::secrets_paths` puts the canonical
    // ~/.config/sirius-harness/secrets.env first and keeps per-app files as
    // fallbacks; the first file to define a name wins, and a file value still
    // beats an inherited shell variable.
    let mut loaded: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for path in harness_engine::providers::secrets_paths().unwrap_or_default() {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let line = line.strip_prefix("export ").unwrap_or(line);
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let name = name.trim();
            if name.is_empty()
                || !name
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                continue;
            }
            let value = value.trim().trim_matches('"').trim_matches('\'');
            if value.is_empty() {
                continue;
            }
            loaded
                .entry(name.to_string())
                .or_insert_with(|| value.to_string());
        }
    }
    for (name, value) in loaded {
        std::env::set_var(name, value);
    }

    if std::env::var_os("HARNESS_PROFILE").is_none() {
        if let Ok(name) = std::fs::read_to_string(&profile_file) {
            let name = name.trim();
            if !name.is_empty() {
                std::env::set_var("HARNESS_PROFILE", name);
            }
        }
    }
    merge_bundled_models(
        &root.join("models.json"),
        include_str!("../config/models.json"),
    );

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

    if let Some(path) = std::env::var_os("HARNESS_REGISTRY") {
        harness_engine::provider_manager::preload_keychain(std::path::Path::new(&path));
    }
    let needs_ui = std::env::args().any(|arg| arg == "serve");
    let ui = if needs_ui {
        let installed = PathBuf::from("/usr/share/altair");
        let ui_candidates = std::env::var_os("ALTAIR_UI_DIR")
            .map(PathBuf::from)
            .into_iter()
            .chain([installed.join("ui"), manifest.join("ui")])
            .collect::<Vec<_>>();
        let ui_root = ui_candidates
            .into_iter()
            .find(|path| path.is_dir())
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
