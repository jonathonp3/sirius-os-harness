use std::path::PathBuf;

pub const CONFIG_NAMESPACE: &str = "sirius-harness";

pub fn config_root() -> PathBuf {
    crate::config_home().join(CONFIG_NAMESPACE)
}

pub fn data_root() -> PathBuf {
    if let Some(namespace) = std::env::var_os("HARNESS_DATA_NAMESPACE") {
        return data_home().join(namespace);
    }
    data_home().join(CONFIG_NAMESPACE)
}

fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|home| PathBuf::from(home).join(".local/share"))
        })
        .unwrap_or_else(|| PathBuf::from(".local/share"))
}
