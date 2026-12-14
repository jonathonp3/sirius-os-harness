//! Explicit, command-backed plugin tools loaded from a JSON file.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use ed25519_dalek::Verifier;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Deserialize)]
pub struct Plugin {
    pub name: String,
    pub description: String,
    pub command: String,
    #[serde(default)]
    pub parameters: serde_json::Value,
    #[serde(default)]
    pub required: Vec<String>,
    #[serde(default = "default_sandbox")]
    pub sandbox: bool,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub revision: u64,
    #[serde(default = "default_api")]
    pub api: String,
    #[serde(default)]
    pub min_harness: String,
    #[serde(default)]
    pub package: String,
    #[serde(default)]
    pub permissions: Permissions,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(skip)]
    pub package_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Permissions {
    #[serde(default)]
    pub network: bool,
    #[serde(default = "default_write")]
    pub write: String,
    #[serde(default)]
    pub host: bool,
    #[serde(default)]
    pub shell: bool,
}

impl Default for Permissions {
    fn default() -> Self {
        Self {
            network: false,
            write: default_write(),
            host: false,
            shell: false,
        }
    }
}

fn default_write() -> String {
    "workspace".to_string()
}

fn default_sandbox() -> bool {
    true
}

fn default_api() -> String {
    "1".to_string()
}

const PLUGIN_API: &str = "1";

const BUNDLED_LINUX_OPS_JSON: &[u8] = include_bytes!("../plugins/linux-ops/plugin.json");
const BUNDLED_LINUX_OPS_PY: &[u8] = include_bytes!("../plugins/linux-ops/bin/linux_ops.py");
const BUNDLED_SYSTEM_PROFILE_PY: &[u8] =
    include_bytes!("../plugins/linux-ops/bin/system_profile.py");
const BUNDLED_JOURNAL_SKILL: &[u8] =
    include_bytes!("../plugins/linux-ops/skills/journal-check/SKILL.md");

fn version_tuple(value: &str) -> (u64, u64, u64) {
    let mut parts = value.trim_start_matches('v').split('.');
    let major = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    (major, minor, patch)
}

#[derive(Debug, Deserialize)]
struct PluginTool {
    name: String,
    description: String,
    command: String,
    #[serde(default)]
    parameters: serde_json::Value,
    #[serde(default)]
    required: Vec<String>,
    #[serde(default = "default_sandbox")]
    sandbox: bool,
    #[serde(default)]
    permissions: Permissions,
}

#[derive(Debug, Deserialize)]
struct PackageFile {
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    revision: u64,
    #[serde(default = "default_api")]
    api: String,
    #[serde(default)]
    min_harness: String,
    #[serde(default)]
    tools: Vec<PluginTool>,
    #[serde(default)]
    permissions: Permissions,
    #[serde(default)]
    skills: Vec<String>,
    #[serde(default)]
    mcp: Option<McpBundle>,
}

#[derive(Debug, Deserialize)]
struct McpBundle {
    name: String,
    command: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: std::collections::HashMap<String, String>,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct PluginFile {
    #[serde(default)]
    plugins: Vec<Plugin>,
}

#[derive(Debug, Deserialize)]
struct Manifest {
    #[serde(default)]
    packages: Vec<ManifestPackage>,
}

#[derive(Debug, Deserialize)]
struct ManifestPackage {
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    revision: u64,
    path: String,
    sha256: String,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn verify_signature(path: &Path, bytes: &[u8]) -> Result<()> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .context("signature path")?;
    let signature_path = path.with_file_name(format!("{file_name}.sig"));
    if !signature_path.is_file() {
        return Ok(());
    }
    let key_hex = std::env::var("HARNESS_PLUGIN_PUBKEY")
        .context("signed plugin requires HARNESS_PLUGIN_PUBKEY")?;
    let key_bytes = hex::decode(key_hex.trim()).context("decoding HARNESS_PLUGIN_PUBKEY")?;
    let key_bytes: [u8; 32] = key_bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("plugin public key must be 32 bytes"))?;
    let key =
        ed25519_dalek::VerifyingKey::from_bytes(&key_bytes).context("invalid plugin public key")?;
    let signature_hex = std::fs::read_to_string(&signature_path)
        .with_context(|| format!("reading {}", signature_path.display()))?;
    let signature = hex::decode(signature_hex.trim()).context("decoding plugin signature")?;
    let signature = ed25519_dalek::Signature::from_slice(&signature)
        .context("invalid plugin signature length")?;
    key.verify(bytes, &signature)
        .map_err(|_| anyhow::anyhow!("plugin signature verification failed"))?;
    Ok(())
}

fn read_signed(path: &Path) -> Result<Vec<u8>> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    verify_signature(path, &bytes)?;
    Ok(bytes)
}

fn validate(plugin: &Plugin, names: &mut std::collections::HashSet<String>) -> Result<()> {
    let valid = !plugin.name.is_empty()
        && plugin.name.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        });
    if !valid {
        bail!(
            "invalid plugin name `{}` (use letters, digits, _ or -)",
            plugin.name
        );
    }
    if !names.insert(plugin.name.clone()) {
        bail!("duplicate plugin name `{}`", plugin.name);
    }
    if plugin.command.trim().is_empty() {
        bail!("plugin `{}` has an empty command", plugin.name);
    }
    if plugin.api != PLUGIN_API {
        bail!(
            "plugin `{}` requires plugin API {}, this harness supports {}",
            plugin.name,
            plugin.api,
            PLUGIN_API
        );
    }
    if !plugin.min_harness.is_empty()
        && version_tuple(&plugin.min_harness) > version_tuple(env!("CARGO_PKG_VERSION"))
    {
        bail!(
            "plugin `{}` requires harness >= {}, this is {}",
            plugin.name,
            plugin.min_harness,
            env!("CARGO_PKG_VERSION")
        );
    }
    Ok(())
}

pub fn load(path: &Path) -> Result<Vec<Plugin>> {
    if path.is_dir() {
        let direct = path.join("plugin.json");
        if direct.is_file() {
            let bytes = read_signed(&direct)?;
            let text = String::from_utf8(bytes).context("plugin.json is not UTF-8")?;
            let value: serde_json::Value = serde_json::from_str(&text)
                .with_context(|| format!("parsing {}", direct.display()))?;
            if value.get("tools").is_some() || value.get("mcp").is_some() {
                return load_package_file(&direct, path);
            }
            let mut plugin: Plugin = serde_json::from_value(value)
                .with_context(|| format!("parsing {}", direct.display()))?;
            plugin.package = plugin.name.clone();
            plugin.package_dir = Some(path.to_path_buf());
            let mut names = std::collections::HashSet::new();
            validate(&plugin, &mut names)?;
            return Ok(vec![plugin]);
        }
        return load_packages(path);
    }

    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading plugins {}", path.display()))?;
    let file: PluginFile = serde_json::from_str(&text)
        .with_context(|| format!("parsing plugins {}", path.display()))?;
    let mut names = std::collections::HashSet::new();
    for plugin in &file.plugins {
        let valid = !plugin.name.is_empty()
            && plugin.name.chars().all(|character| {
                character.is_ascii_alphanumeric() || character == '_' || character == '-'
            });
        if !valid {
            bail!(
                "invalid plugin name `{}` (use letters, digits, _ or -)",
                plugin.name
            );
        }
        if !names.insert(plugin.name.clone()) {
            bail!("duplicate plugin name `{}`", plugin.name);
        }
        if plugin.command.trim().is_empty() {
            bail!("plugin `{}` has an empty command", plugin.name);
        }
    }
    Ok(file.plugins)
}

fn load_package_file(path: &Path, package_dir: &Path) -> Result<Vec<Plugin>> {
    let package: PackageFile = serde_json::from_str(
        &std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?,
    )
    .with_context(|| format!("parsing {}", path.display()))?;
    let mut plugins = Vec::new();
    let mut names = std::collections::HashSet::new();
    for tool in package.tools {
        let plugin = Plugin {
            name: tool.name,
            description: tool.description,
            command: tool.command,
            parameters: tool.parameters,
            required: tool.required,
            sandbox: tool.sandbox,
            version: package.version.clone(),
            revision: package.revision,
            api: package.api.clone(),
            min_harness: package.min_harness.clone(),
            package: package.name.clone(),
            permissions: tool.permissions.clone(),
            skills: package.skills.clone(),
            package_dir: Some(package_dir.to_path_buf()),
        };
        validate(&plugin, &mut names)?;
        plugins.push(plugin);
    }
    Ok(plugins)
}

fn load_packages(root: &Path) -> Result<Vec<Plugin>> {
    let manifest_path = root.join("manifest.json");
    let mut plugins = Vec::new();
    let mut names = std::collections::HashSet::new();
    if manifest_path.is_file() {
        let raw =
            String::from_utf8(read_signed(&manifest_path)?).context("manifest is not UTF-8")?;
        let manifest: Manifest = serde_json::from_str(&raw)
            .with_context(|| format!("parsing {}", manifest_path.display()))?;
        for package in manifest.packages {
            let plugin_path = root.join(&package.path);
            let bytes = read_signed(&plugin_path)?;
            let actual = sha256_hex(&bytes);
            if actual != package.sha256 {
                bail!(
                    "plugin package `{}` failed SHA-256 verification",
                    package.name
                );
            }
            let mut plugin: Plugin = serde_json::from_slice(&bytes)
                .with_context(|| format!("parsing {}", plugin_path.display()))?;
            if plugin.version.is_empty() {
                plugin.version = package.version;
            }
            if plugin.revision == 0 {
                plugin.revision = package.revision;
            }
            if plugin.package.is_empty() {
                plugin.package = plugin.name.clone();
            }
            plugin.package_dir = plugin_path.parent().map(Path::to_path_buf);
            validate(&plugin, &mut names)?;
            plugins.push(plugin);
        }
        return Ok(plugins);
    }
    let entries = std::fs::read_dir(root)
        .with_context(|| format!("reading plugin directory {}", root.display()))?;
    for entry in entries.flatten() {
        let plugin_path = entry.path().join("plugin.json");
        if !plugin_path.is_file() {
            continue;
        }
        let text =
            String::from_utf8(read_signed(&plugin_path)?).context("plugin.json is not UTF-8")?;
        let value: serde_json::Value = serde_json::from_str(&text)
            .with_context(|| format!("parsing {}", plugin_path.display()))?;
        if value.get("tools").is_some() || value.get("mcp").is_some() {
            let package_dir = plugin_path.parent().context("plugin directory")?;
            plugins.extend(load_package_file(&plugin_path, package_dir)?);
            continue;
        }
        let mut plugin: Plugin = serde_json::from_value(value)
            .with_context(|| format!("parsing {}", plugin_path.display()))?;
        if plugin.package.is_empty() {
            plugin.package = plugin.name.clone();
        }
        plugin.package_dir = plugin_path.parent().map(Path::to_path_buf);
        validate(&plugin, &mut names)?;
        plugins.push(plugin);
    }
    Ok(plugins)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Installed {
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub revision: u64,
    #[serde(default = "default_api")]
    pub api: String,
    #[serde(default)]
    pub min_harness: String,
    #[serde(default)]
    pub enabled: bool,
    pub path: String,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub mcp: Vec<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub previous: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Registry {
    #[serde(default)]
    plugins: Vec<Installed>,
}

pub fn registry_dir() -> PathBuf {
    crate::config_root().join("plugins")
}

pub fn bootstrap_bundled() -> Result<()> {
    let destination = registry_dir().join("linux-ops");
    let mut registry = load_registry()?;
    if registry
        .plugins
        .iter()
        .any(|entry| entry.name == "linux-ops")
    {
        return Ok(());
    }
    if !destination.join("plugin.json").is_file() {
        std::fs::create_dir_all(destination.join("bin"))?;
        std::fs::write(destination.join("plugin.json"), BUNDLED_LINUX_OPS_JSON)?;
        std::fs::write(destination.join("bin/linux_ops.py"), BUNDLED_LINUX_OPS_PY)?;
        std::fs::write(
            destination.join("bin/system_profile.py"),
            BUNDLED_SYSTEM_PROFILE_PY,
        )?;
        std::fs::create_dir_all(destination.join("skills/journal-check"))?;
        std::fs::write(
            destination.join("skills/journal-check/SKILL.md"),
            BUNDLED_JOURNAL_SKILL,
        )?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for name in ["bin/linux_ops.py", "bin/system_profile.py"] {
                let path = destination.join(name);
                if let Ok(metadata) = std::fs::metadata(&path) {
                    let mut permissions = metadata.permissions();
                    permissions.set_mode(0o755);
                    let _ = std::fs::set_permissions(path, permissions);
                }
            }
        }
    }
    let loaded = load(&destination)?;
    let installed_skills = install_skills(&destination, &loaded)?;
    let Some(first) = loaded.first() else {
        bail!("bundled linux-ops package is empty");
    };
    registry.plugins.push(Installed {
        name: "linux-ops".to_string(),
        version: first.version.clone(),
        revision: first.revision,
        api: first.api.clone(),
        min_harness: first.min_harness.clone(),
        enabled: true,
        path: "linux-ops".to_string(),
        tools: loaded.iter().map(|plugin| plugin.name.clone()).collect(),
        mcp: Vec::new(),
        skills: installed_skills,
        previous: None,
    });
    save_registry(&registry)?;
    Ok(())
}

fn registry_path() -> PathBuf {
    registry_dir().join("registry.json")
}

fn load_registry() -> Result<Registry> {
    let path = registry_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Registry::default()),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

fn save_registry(registry: &Registry) -> Result<()> {
    let path = registry_path();
    std::fs::create_dir_all(path.parent().context("registry parent")?)?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, serde_json::to_string_pretty(registry)?)?;
    std::fs::rename(temp, path)?;
    Ok(())
}

pub fn list_installed() -> Result<Vec<Installed>> {
    Ok(load_registry()?.plugins)
}

fn hydrate_registry_mcp(registry: &mut Registry) -> bool {
    for entry in &mut registry.plugins {
        let plugin_path = registry_dir().join(&entry.path).join("plugin.json");
        let package = std::fs::read_to_string(&plugin_path)
            .ok()
            .and_then(|text| serde_json::from_str::<PackageFile>(&text).ok());
        if entry.mcp.is_empty() {
            if let Some(name) = package
                .as_ref()
                .and_then(|package| package.mcp.as_ref())
                .map(|bundle| bundle.name.clone())
            {
                entry.mcp.push(name);
            }
        }
        if entry.skills.is_empty() {
            // Records written before skill ownership was tracked hold manifest
            // paths (`skills/<name>/SKILL.md`), but skills are matched by the
            // `name` in their frontmatter. Store the installed directory names
            // instead, which is what the prompt and settings toggles compare.
            if let Some(skills) = package.as_ref().map(|package| package.skills.clone()) {
                entry.skills = installed_skill_names(&skills);
            }
        }
    }
    true
}

pub fn load_installed() -> Result<Vec<Plugin>> {
    let mut registry = load_registry()?;
    // Rewriting the registry also materialises the `mcp` placeholder for
    // records created before MCP ownership was tracked.
    hydrate_registry_mcp(&mut registry);
    save_registry(&registry)?;
    let mut plugins = Vec::new();
    for entry in registry
        .plugins
        .into_iter()
        .filter(|entry| entry.enabled && crate::capabilities::plugin_visible(&entry.name))
    {
        let path = registry_dir().join(&entry.path);
        for plugin in load(&path)? {
            if crate::capabilities::tool_visible(&plugin.package, &plugin.name) {
                plugins.push(plugin);
            }
        }
    }
    Ok(plugins)
}

fn install_archive(source: &Path) -> Result<Installed> {
    let temp = std::env::temp_dir().join(format!("sirius-harness-plugin-{}", std::process::id()));
    if temp.exists() {
        std::fs::remove_dir_all(&temp)?;
    }
    std::fs::create_dir_all(&temp)?;
    let file =
        std::fs::File::open(source).with_context(|| format!("opening {}", source.display()))?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?;
        if path.is_absolute()
            || path.components().any(|component| {
                matches!(
                    component,
                    std::path::Component::ParentDir | std::path::Component::RootDir
                )
            })
        {
            bail!(
                "archive entry escapes the install directory: {}",
                path.display()
            );
        }
        entry.unpack_in(&temp)?;
    }
    let root = if temp.join("plugin.json").is_file() {
        temp.clone()
    } else {
        let candidates: Vec<PathBuf> = std::fs::read_dir(&temp)?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.join("plugin.json").is_file())
            .collect();
        if candidates.len() != 1 {
            bail!("archive must contain one plugin package root");
        }
        candidates[0].clone()
    };
    let result = install_from_dir(&root);
    let _ = std::fs::remove_dir_all(&temp);
    result
}

fn copy_dir(source: &Path, destination: &Path) -> Result<()> {
    std::fs::create_dir_all(destination)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

async fn download_plugin(url: &str) -> Result<Vec<u8>> {
    if !url.starts_with("https://") {
        bail!("plugin URL must use https");
    }
    let response = reqwest::get(url).await.context("downloading plugin")?;
    if !response.status().is_success() {
        bail!("downloading plugin: HTTP {}", response.status());
    }
    if response.content_length().unwrap_or(0) > 50 * 1024 * 1024 {
        bail!("plugin archive is too large");
    }
    let bytes = response.bytes().await.context("reading plugin archive")?;
    if bytes.len() > 50 * 1024 * 1024 {
        bail!("plugin archive is too large");
    }
    Ok(bytes.to_vec())
}

fn install_archive_bytes(bytes: &[u8]) -> Result<Installed> {
    let temp = std::env::temp_dir().join(format!(
        "sirius-harness-download-{}.tar.gz",
        std::process::id()
    ));
    std::fs::write(&temp, bytes).with_context(|| format!("writing {}", temp.display()))?;
    let result = install_archive(&temp);
    let _ = std::fs::remove_file(&temp);
    result
}

pub async fn install_url(url: &str) -> Result<Installed> {
    install_archive_bytes(&download_plugin(url).await?)
}

pub const CATALOG_URL: &str =
    "https://raw.githubusercontent.com/jonathonp3/sirius-os-localharness/main/plugins.json";

pub const UPDATE_MANIFEST_URL: &str =
    "https://github.com/jonathonp3/sirius-os-harness/releases/download/latest-updates/updates.json";

const UPDATE_PUBLIC_KEY_HEX: &str =
    "4b20663046e42d7f22eaea034fc6eb7595b9d3b1e3e93b9852377ef0430c3350";

pub async fn catalog(url: Option<&str>) -> Result<serde_json::Value> {
    let url = url.unwrap_or(CATALOG_URL);
    let response = reqwest::get(url)
        .await
        .context("downloading plugin catalog")?;
    if !response.status().is_success() {
        bail!("catalog: HTTP {}", response.status());
    }
    let value: serde_json::Value = response.json().await.context("parsing plugin catalog")?;
    Ok(value)
}

pub async fn install_from_catalog(
    name: &str,
    version: Option<&str>,
    url: Option<&str>,
) -> Result<Installed> {
    let catalog = catalog(url).await?;
    let entry = catalog
        .get("plugins")
        .and_then(|plugins| plugins.get(name))
        .with_context(|| format!("plugin `{name}` is not in the catalog"))?;
    let version = version
        .map(ToString::to_string)
        .or_else(|| {
            entry
                .get("latest")
                .and_then(serde_json::Value::as_str)
                .map(ToString::to_string)
        })
        .context("catalog entry has no latest version")?;
    let package = entry
        .get("versions")
        .and_then(|versions| versions.get(&version))
        .with_context(|| format!("plugin `{name}` has no version `{version}`"))?;
    let archive = package
        .get("url")
        .and_then(serde_json::Value::as_str)
        .context("catalog entry has no archive URL")?;
    let bytes = download_plugin(archive).await?;
    if let Some(expected) = package.get("sha256").and_then(serde_json::Value::as_str) {
        let actual = sha256_hex(&bytes);
        if !expected.eq_ignore_ascii_case(&actual) {
            bail!("catalog SHA-256 mismatch for `{name}`");
        }
    }
    install_archive_bytes(&bytes)
}

pub fn install(source: &Path) -> Result<Installed> {
    if source.is_file() {
        return install_archive(source);
    }
    install_from_dir(source)
}

fn skills_config_dir() -> Result<PathBuf> {
    Ok(crate::config_root().join("skills"))
}

/// Directory name a manifest skill path installs to.
///
/// `skills/photocraft-design/SKILL.md` installs as `photocraft-design`, which
/// is the `name` in the skill's frontmatter and therefore the key the prompt
/// and the settings toggles match on.
fn skill_dir_name(relative: &Path, fallback: &str) -> String {
    relative
        .parent()
        .and_then(|parent| parent.file_name())
        .and_then(|name| name.to_str())
        .filter(|name| *name != "skills")
        .unwrap_or(fallback)
        .to_string()
}

/// Installed skill names for a list of manifest skill paths.
pub fn installed_skill_names(skills: &[String]) -> Vec<String> {
    skills
        .iter()
        .map(|relative| skill_dir_name(Path::new(relative), ""))
        .filter(|name| !name.is_empty())
        .collect()
}

fn install_skill_files(
    package_dir: &Path,
    skills: &[String],
    fallback_name: &str,
) -> Result<Vec<String>> {
    let mut installed = Vec::new();
    for relative in skills {
        let relative = Path::new(relative);
        if relative.is_absolute()
            || relative
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir))
        {
            bail!("invalid skill path `{}`", relative.display());
        }
        let source = package_dir.join(relative);
        if !source.is_file() {
            bail!("skill file `{}` is missing", source.display());
        }
        let source = source
            .canonicalize()
            .with_context(|| format!("resolving {}", source.display()))?;
        if !source.starts_with(package_dir) {
            bail!("skill path escapes package: {}", source.display());
        }
        let name = skill_dir_name(relative, fallback_name);
        let destination = skills_config_dir()?.join(&name);
        std::fs::create_dir_all(&destination)?;
        std::fs::copy(&source, destination.join("SKILL.md"))?;
        installed.push(name);
    }
    Ok(installed)
}

fn install_skills(package_dir: &Path, plugins: &[Plugin]) -> Result<Vec<String>> {
    let mut installed = Vec::new();
    for plugin in plugins {
        installed.extend(install_skill_files(
            package_dir,
            &plugin.skills,
            &plugin.name,
        )?);
    }
    Ok(installed)
}

fn merge_mcp_config(bundle: &McpBundle) -> Result<PathBuf> {
    let home = std::env::var_os("HOME").context("HOME is not set")?;
    let path = std::env::var_os("HARNESS_MCP_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(home).join(".harness/mcp.json"));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut root: serde_json::Value = if path.exists() {
        serde_json::from_str(&std::fs::read_to_string(&path)?)
            .with_context(|| format!("parsing {}", path.display()))?
    } else {
        serde_json::json!({ "servers": [] })
    };
    let servers = root
        .get_mut("servers")
        .and_then(serde_json::Value::as_array_mut)
        .context("mcp.json has no servers array")?;
    servers.retain(|server| {
        server.get("name").and_then(serde_json::Value::as_str) != Some(&bundle.name)
    });
    let home = std::env::var("HOME").context("HOME is not set")?;
    let host_home = std::env::var("HARNESS_HOST_HOME").unwrap_or_else(|_| home.clone());
    let expand = |value: &str| value.replace("%h", &host_home);
    let args: Vec<String> = bundle.args.iter().map(|arg| expand(arg)).collect();
    let env: std::collections::HashMap<String, String> = bundle
        .env
        .iter()
        .map(|(key, value)| (key.clone(), expand(value)))
        .collect();
    servers.push(serde_json::json!({
        "name": bundle.name,
        "command": expand(&bundle.command),
        "args": args,
        "env": env,
        "url": bundle.url.as_deref().map(expand),
    }));
    std::fs::write(&path, serde_json::to_string_pretty(&root)? + "\n")?;
    Ok(path)
}

fn install_mcp_bundle(source: &Path) -> Result<Installed> {
    let direct = source.join("plugin.json");
    let text = std::fs::read_to_string(&direct)
        .with_context(|| format!("reading {}", direct.display()))?;
    let package: PackageFile =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", direct.display()))?;
    let bundle = package.mcp.context("plugin has no mcp bundle")?;
    let destination = registry_dir().join(&package.name);
    if destination.exists() {
        std::fs::remove_dir_all(&destination)?;
    }
    copy_dir(source, &destination)?;
    let installed_skills = install_skill_files(&destination, &package.skills, &package.name)?;
    merge_mcp_config(&bundle)?;
    let mut registry = load_registry()?;
    registry.plugins.retain(|entry| entry.name != package.name);
    let mcp_names = vec![bundle.name.clone()];
    let entry = Installed {
        name: package.name.clone(),
        version: package.version,
        revision: package.revision,
        api: package.api,
        min_harness: package.min_harness,
        enabled: true,
        path: package.name,
        tools: Vec::new(),
        mcp: mcp_names,
        skills: installed_skills,
        previous: None,
    };
    registry.plugins.push(entry.clone());
    save_registry(&registry)?;
    Ok(entry)
}

fn install_from_dir(source: &Path) -> Result<Installed> {
    let loaded = load(source)?;
    if loaded.is_empty() {
        return install_mcp_bundle(source);
    }
    let Some(first) = loaded.first() else {
        bail!("empty plugin package");
    };
    let package_name = first.package.clone();
    let destination = registry_dir().join(&package_name);
    let mut registry = load_registry()?;
    let previous = registry
        .plugins
        .iter()
        .find(|entry| entry.name == package_name)
        .map(|entry| entry.version.clone());
    if destination.exists() {
        if let Some(old_version) = previous.as_deref() {
            let backup = registry_dir()
                .join("versions")
                .join(&package_name)
                .join(old_version);
            if backup.exists() {
                std::fs::remove_dir_all(&backup)?;
            }
            copy_dir(&destination, &backup)?;
        }
        std::fs::remove_dir_all(&destination)?;
    }
    copy_dir(source, &destination)?;
    let installed_skills = install_skills(&destination, &loaded)?;
    registry.plugins.retain(|entry| entry.name != package_name);
    let entry = Installed {
        name: package_name.clone(),
        version: first.version.clone(),
        revision: first.revision,
        api: first.api.clone(),
        min_harness: first.min_harness.clone(),
        enabled: true,
        path: package_name,
        tools: loaded.iter().map(|plugin| plugin.name.clone()).collect(),
        mcp: Vec::new(),
        skills: installed_skills,
        previous,
    };
    registry.plugins.push(entry.clone());
    save_registry(&registry)?;
    Ok(entry)
}

pub fn rollback(name: &str) -> Result<bool> {
    let mut registry = load_registry()?;
    let Some(index) = registry.plugins.iter().position(|entry| entry.name == name) else {
        return Ok(false);
    };
    let entry = registry.plugins[index].clone();
    let Some(previous) = entry.previous.clone() else {
        bail!("plugin `{name}` has no previous version");
    };
    let current = registry_dir().join(&entry.path);
    let backup = registry_dir().join("versions").join(name).join(&previous);
    if !backup.is_dir() {
        bail!("previous version `{previous}` for `{name}` is missing");
    }
    let current_version = entry.version.clone();
    if current.exists() {
        let save = registry_dir()
            .join("versions")
            .join(name)
            .join(&current_version);
        if save.exists() {
            std::fs::remove_dir_all(&save)?;
        }
        copy_dir(&current, &save)?;
        std::fs::remove_dir_all(&current)?;
    }
    copy_dir(&backup, &current)?;
    let loaded = load(&current)?;
    let Some(first) = loaded.first() else {
        bail!("rolled-back package is empty");
    };
    let updated = Installed {
        name: name.to_string(),
        version: first.version.clone(),
        revision: first.revision,
        api: first.api.clone(),
        min_harness: first.min_harness.clone(),
        enabled: entry.enabled,
        path: entry.path,
        tools: loaded.iter().map(|plugin| plugin.name.clone()).collect(),
        mcp: entry.mcp,
        skills: entry.skills,
        previous: Some(current_version),
    };
    registry.plugins[index] = updated;
    save_registry(&registry)?;
    Ok(true)
}

pub fn set_enabled(name: &str, enabled: bool) -> Result<bool> {
    let mut registry = load_registry()?;
    let Some(entry) = registry.plugins.iter_mut().find(|entry| entry.name == name) else {
        return Ok(false);
    };
    entry.enabled = enabled;
    let skills = entry.skills.clone();
    save_registry(&registry)?;
    // A plugin's bundled skills belong to the plugin. Disabling the plugin
    // must also drop those skills from the prompt, otherwise the skill
    // description keeps costing tokens after the user turned the plugin off.
    set_skills_disabled(&skills, !enabled)?;
    Ok(true)
}

/// Add or remove names in the `skills` list of `gtk-disabled.json`.
///
/// Missing or malformed state is treated as empty rather than an error, so a
/// corrupt settings file cannot block enabling or disabling a plugin.
fn set_skills_disabled(skills: &[String], disabled: bool) -> Result<()> {
    if skills.is_empty() {
        return Ok(());
    }
    let path = crate::config_root().join("gtk-disabled.json");
    let mut value: serde_json::Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| serde_json::json!({ "plugins": [], "skills": [] }));
    if !value.is_object() {
        value = serde_json::json!({ "plugins": [], "skills": [] });
    }
    let root = value
        .as_object_mut()
        .context("settings root is not an object")?;
    let items = root
        .entry("skills")
        .or_insert_with(|| serde_json::json!([]));
    if !items.is_array() {
        *items = serde_json::json!([]);
    }
    let list = items.as_array_mut().context("skills is not an array")?;
    for skill in skills {
        let present = list
            .iter()
            .any(|item| item.as_str() == Some(skill.as_str()));
        if disabled && !present {
            list.push(serde_json::Value::String(skill.clone()));
        } else if !disabled && present {
            list.retain(|item| item.as_str() != Some(skill.as_str()));
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, serde_json::to_string_pretty(&value)? + "\n")?;
    Ok(())
}

pub fn remove(name: &str) -> Result<bool> {
    let mut registry = load_registry()?;
    let before = registry.plugins.len();
    registry.plugins.retain(|entry| entry.name != name);
    if registry.plugins.len() == before {
        return Ok(false);
    }
    let destination = registry_dir().join(name);
    if destination.exists() {
        std::fs::remove_dir_all(destination)?;
    }
    let versions = registry_dir().join("versions").join(name);
    if versions.exists() {
        std::fs::remove_dir_all(versions)?;
    }
    save_registry(&registry)?;
    Ok(true)
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct UpdateReport {
    pub version: String,
    pub plugins: Vec<String>,
    pub skills: Vec<String>,
    pub managed_plugins: Vec<String>,
    pub managed_skills: Vec<String>,
    pub errors: Vec<String>,
}

impl UpdateReport {
    pub fn updated(&self) -> bool {
        !self.plugins.is_empty() || !self.skills.is_empty()
    }

    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if !self.plugins.is_empty() {
            parts.push(format!("Plugins updated: {}", self.plugins.join(", ")));
        }
        if !self.skills.is_empty() {
            parts.push(format!("Skills updated: {}", self.skills.join(", ")));
        }
        if !self.errors.is_empty() {
            parts.push(format!("Some updates failed: {}", self.errors.join("; ")));
        }
        if parts.is_empty() {
            "Plugins and skills are already up to date.".to_string()
        } else {
            parts.join("\n\n")
        }
    }
}

#[derive(Debug, Deserialize)]
struct UpdateManifest {
    version: String,
    archive: String,
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    signature: Option<String>,
    #[serde(default)]
    plugins: Vec<String>,
    #[serde(default)]
    skills: Vec<String>,
}

fn update_signing_payload(manifest: &UpdateManifest) -> Vec<u8> {
    format!(
        "sirius-updates-v1\n{}\n{}\n{}\n{}\n{}",
        manifest.version,
        manifest.archive,
        manifest.sha256.as_deref().unwrap_or(""),
        manifest.plugins.join(","),
        manifest.skills.join(","),
    )
    .into_bytes()
}

fn verify_update_signature(manifest: &UpdateManifest) -> Result<()> {
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};
    let signature_hex = manifest
        .signature
        .as_deref()
        .context("update manifest is unsigned")?;
    let signature_bytes = hex::decode(signature_hex).context("decoding update signature")?;
    let signature = Signature::from_slice(&signature_bytes).context("invalid update signature")?;
    let key_bytes = hex::decode(UPDATE_PUBLIC_KEY_HEX).context("decoding update public key")?;
    let key = VerifyingKey::from_bytes(
        key_bytes
            .as_slice()
            .try_into()
            .context("invalid update public key length")?,
    )
    .context("invalid update public key")?;
    key.verify(&update_signing_payload(manifest), &signature)
        .context("update manifest signature verification failed")
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct UpdateState {
    version: String,
    #[serde(default)]
    plugins: Vec<String>,
    #[serde(default)]
    skills: Vec<String>,
}

fn update_state_path() -> PathBuf {
    crate::config_root().join("update-state.json")
}

fn load_update_state() -> UpdateState {
    let path = update_state_path();
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_update_state(state: &UpdateState) -> Result<()> {
    let path = update_state_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, serde_json::to_string_pretty(state)? + "\n")?;
    Ok(())
}

fn remove_managed_plugin(name: &str) -> Result<()> {
    let package_path = registry_dir().join(name);
    let package_mcp = std::fs::read_to_string(package_path.join("plugin.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<PackageFile>(&text).ok())
        .and_then(|package| package.mcp.map(|bundle| bundle.name));
    let registry = load_registry()?;
    let mut mcp_names = registry
        .plugins
        .iter()
        .find(|entry| entry.name == name)
        .map(|entry| entry.mcp.clone())
        .unwrap_or_default();
    if let Some(mcp_name) = package_mcp {
        mcp_names.push(mcp_name);
    }
    mcp_names.sort();
    mcp_names.dedup();
    let mut registry = load_registry()?;
    registry.plugins.retain(|entry| entry.name != name);
    save_registry(&registry)?;
    for mcp_name in mcp_names {
        remove_mcp_entry(&mcp_name)?;
    }
    let destination = package_path;
    if destination.exists() {
        std::fs::remove_dir_all(&destination)?;
    }
    let versions = registry_dir().join("versions").join(name);
    if versions.exists() {
        std::fs::remove_dir_all(&versions)?;
    }
    Ok(())
}

fn remove_mcp_entry(name: &str) -> Result<()> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut paths = vec![
        home.join(".harness/mcp.json"),
        crate::config_home().join("lyra/mcp.json"),
    ];
    if let Some(path) = std::env::var_os("HARNESS_MCP_CONFIG") {
        let path = PathBuf::from(path);
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    for path in paths {
        if !path.is_file() {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let Some(servers) = value
            .get_mut("servers")
            .and_then(serde_json::Value::as_array_mut)
        else {
            continue;
        };
        let before = servers.len();
        servers
            .retain(|server| server.get("name").and_then(serde_json::Value::as_str) != Some(name));
        if servers.len() != before {
            std::fs::write(&path, serde_json::to_string_pretty(&value)? + "\n")?;
        }
    }
    Ok(())
}

fn remove_managed_skill(name: &str) -> Result<()> {
    let destination = skills_config_dir()?.join(name);
    if destination.exists() {
        std::fs::remove_dir_all(&destination)?;
    }
    Ok(())
}

fn clear_managed_disabled(plugins: &[String], skills: &[String]) -> Result<()> {
    let path = crate::config_root().join("gtk-disabled.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(());
    };
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Ok(());
    };
    for (key, names) in [("plugins", plugins), ("skills", skills)] {
        if let Some(items) = value.get_mut(key).and_then(serde_json::Value::as_array_mut) {
            items.retain(|item| {
                item.as_str()
                    .map(|name| !names.iter().any(|managed| managed == name))
                    .unwrap_or(true)
            });
        }
    }
    std::fs::write(&path, serde_json::to_string_pretty(&value)? + "\n")?;
    Ok(())
}

fn install_skill_tree(source: &Path, installed: &mut Vec<String>) -> Result<()> {
    if !source.is_dir() {
        return Ok(());
    }
    let destination_root = skills_config_dir()?;
    for entry in std::fs::read_dir(source)?.flatten() {
        let path = entry.path();
        if !path.is_dir() || !path.join("SKILL.md").is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let destination = destination_root.join(name);
        copy_dir(&path, &destination)?;
        if !installed.iter().any(|item| item == name) {
            installed.push(name.to_string());
        }
    }
    Ok(())
}

fn unpack_update_archive(bytes: &[u8]) -> Result<PathBuf> {
    let temp = std::env::temp_dir().join(format!(
        "sirius-harness-update-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
    ));
    if temp.exists() {
        std::fs::remove_dir_all(&temp)?;
    }
    std::fs::create_dir_all(&temp)?;
    let decoder = flate2::read::GzDecoder::new(bytes);
    let mut archive = tar::Archive::new(decoder);
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?;
        if path.is_absolute()
            || path.components().any(|component| {
                matches!(
                    component,
                    std::path::Component::ParentDir | std::path::Component::RootDir
                )
            })
        {
            bail!("update archive entry escapes the temporary directory");
        }
        entry.unpack_in(&temp)?;
    }
    if temp.join("apps").is_dir() {
        return Ok(temp.clone());
    }
    let candidates: Vec<PathBuf> = std::fs::read_dir(&temp)?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("apps").is_dir())
        .collect();
    if candidates.len() != 1 {
        bail!("update archive must contain one repository root");
    }
    Ok(candidates[0].clone())
}

pub async fn auto_update() -> Result<UpdateReport> {
    auto_update_from(UPDATE_MANIFEST_URL).await
}

pub async fn auto_update_from(manifest_url: &str) -> Result<UpdateReport> {
    if !manifest_url.starts_with("https://") {
        bail!("update manifest URL must use https");
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .context("building update client")?;
    let manifest: UpdateManifest = client
        .get(manifest_url)
        .send()
        .await
        .context("checking update manifest")?
        .error_for_status()
        .context("checking update manifest")?
        .json()
        .await
        .context("parsing update manifest")?;
    verify_update_signature(&manifest)?;
    if manifest.version.trim().is_empty() {
        bail!("update manifest has no version");
    }
    let state = load_update_state();
    let needs_managed_sync =
        !manifest.plugins.is_empty() && state.plugins.is_empty() && state.skills.is_empty();
    if state.version == manifest.version && !needs_managed_sync {
        return Ok(UpdateReport {
            version: manifest.version,
            managed_plugins: manifest.plugins,
            managed_skills: manifest.skills,
            ..UpdateReport::default()
        });
    }
    if !manifest.archive.starts_with("https://") {
        bail!("update archive URL must use https");
    }
    let response = client
        .get(&manifest.archive)
        .send()
        .await
        .context("downloading update archive")?
        .error_for_status()
        .context("downloading update archive")?;
    if response.content_length().unwrap_or(0) > 40 * 1024 * 1024 {
        bail!("update archive is too large");
    }
    let bytes = response.bytes().await.context("reading update archive")?;
    if bytes.len() > 40 * 1024 * 1024 {
        bail!("update archive is too large");
    }
    if let Some(expected) = manifest.sha256.as_deref() {
        let actual = sha256_hex(&bytes);
        if !expected.eq_ignore_ascii_case(&actual) {
            bail!("update archive SHA-256 mismatch: expected {expected}, got {actual}");
        }
    }
    let root = unpack_update_archive(&bytes)?;
    let mut report = UpdateReport {
        version: manifest.version.clone(),
        managed_plugins: manifest.plugins.clone(),
        managed_skills: manifest.skills.clone(),
        ..UpdateReport::default()
    };
    let previous = state;
    if !manifest.plugins.is_empty() {
        for name in previous
            .plugins
            .iter()
            .filter(|name| !manifest.plugins.iter().any(|next| next == *name))
        {
            if let Err(error) = remove_managed_plugin(name) {
                report
                    .errors
                    .push(format!("removing plugin {name}: {error:#}"));
            }
        }
    }
    if !manifest.skills.is_empty() {
        for name in previous
            .skills
            .iter()
            .filter(|name| !manifest.skills.iter().any(|next| next == *name))
        {
            if let Err(error) = remove_managed_skill(name) {
                report
                    .errors
                    .push(format!("removing skill {name}: {error:#}"));
            }
        }
    }
    for relative in ["apps/vega-gtk/assets/skills", "content/skills"] {
        let path = root.join(relative);
        if !path.is_dir() {
            continue;
        }
        if let Err(error) = install_skill_tree(&path, &mut report.skills) {
            report.errors.push(format!("{relative}: {error:#}"));
        }
    }
    let plugins_root = ["content/plugins"]
        .into_iter()
        .map(|relative| root.join(relative))
        .find(|path| path.is_dir())
        .unwrap_or_else(|| root.join("content/plugins"));
    if plugins_root.is_dir() {
        match std::fs::read_dir(&plugins_root) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if !path.join("plugin.json").is_file() {
                        continue;
                    }
                    match install(&path) {
                        Ok(installed) => {
                            if !report.plugins.iter().any(|item| item == &installed.name) {
                                report.plugins.push(installed.name);
                            }
                        }
                        Err(error) => report.errors.push(format!("{}: {error:#}", path.display())),
                    }
                }
            }
            Err(error) => report.errors.push(format!("plugins: {error}")),
        }
    }
    if report.errors.is_empty() {
        if let Err(error) = clear_managed_disabled(&manifest.plugins, &manifest.skills) {
            report
                .errors
                .push(format!("enabling managed items: {error:#}"));
        }
    }
    if report.errors.is_empty() {
        save_update_state(&UpdateState {
            version: manifest.version,
            plugins: manifest.plugins,
            skills: manifest.skills,
        })?;
    }
    let _ = std::fs::remove_dir_all(&root);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(version_tuple("1.2.3") > version_tuple("1.2.2"));
        assert!(version_tuple("2.0.0") > version_tuple("1.9.9"));
        assert_eq!(version_tuple("1.2"), version_tuple("1.2.0"));
    }

    #[test]
    fn hashes_are_stable() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn default_permissions_are_restrictive() {
        let permissions = Permissions::default();
        assert!(!permissions.network);
        assert!(!permissions.host);
        assert_eq!(permissions.write, "workspace");
    }
}
