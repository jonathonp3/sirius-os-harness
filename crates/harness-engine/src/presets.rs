//! Shared prompt-template library and reusable workflow presets.
//!
//! Built-in prompt templates ship with the app. User templates and workflow
//! presets live under the shared Sirius Harness config directory so Vega and
//! Lyra can use the same library.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptTemplate {
    pub id: String,
    pub title: String,
    pub description: String,
    pub content: String,
    #[serde(default)]
    pub builtin: bool,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WorkflowSettings {
    #[serde(default)]
    pub effort: String,
    #[serde(default)]
    pub teamwork: bool,
    #[serde(default)]
    pub orchestrator: bool,
    #[serde(default)]
    pub plan: bool,
    #[serde(default)]
    pub permission: String,
    #[serde(default)]
    pub web: bool,
    #[serde(default)]
    pub documents: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowPreset {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub prompt: String,
    pub settings: WorkflowSettings,
    pub updated_at: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PromptFile {
    #[serde(default)]
    templates: Vec<PromptTemplate>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PresetFile {
    #[serde(default)]
    presets: Vec<WorkflowPreset>,
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn prompt_file(root: &Path) -> PathBuf {
    root.join("prompt-library.json")
}

fn preset_file(root: &Path) -> PathBuf {
    root.join("workflow-presets.json")
}

fn read_json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> Result<T> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, serde_json::to_string_pretty(value)? + "\n")?;
    fs::rename(&temp, path)?;
    Ok(())
}

fn slug(value: &str) -> String {
    let mut out = String::new();
    for character in value.chars() {
        if character.is_ascii_alphanumeric() {
            out.push(character.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() { "item".to_string() } else { out }
}

fn truncate(value: &str, limit: usize) -> String {
    value.trim().chars().take(limit).collect()
}

fn builtin_prompt_templates() -> Vec<PromptTemplate> {
    vec![
        PromptTemplate {
            id: "builtin-task-brief".into(),
            title: "Task brief".into(),
            description: "Blank structure for writing a clear Vega task prompt by hand.".into(),
            content: include_str!("../../../prompt-templates/vega-task-brief.md").into(),
            builtin: true,
            updated_at: 0,
        },
        PromptTemplate {
            id: "builtin-task-formatter".into(),
            title: "Task formatter".into(),
            description: "Turn a rough request into a bounded, verifiable Vega prompt.".into(),
            content: include_str!("../../../prompt-templates/vega-task-formatter.md").into(),
            builtin: true,
            updated_at: 0,
        },
        PromptTemplate {
            id: "builtin-website-from-readme".into(),
            title: "Example — website from README".into(),
            description: "A filled example for building a project website from its README.".into(),
            content: include_str!("../../../prompt-templates/example-website-from-readme.md").into(),
            builtin: true,
            updated_at: 0,
        },
    ]
}

fn prompt_templates_in(root: &Path) -> Result<Vec<PromptTemplate>> {
    let file: PromptFile = read_json(&prompt_file(root))?;
    let mut templates = builtin_prompt_templates();
    let mut user = file
        .templates
        .into_iter()
        .map(|mut template| {
            template.builtin = false;
            template
        })
        .collect::<Vec<_>>();
    user.sort_by(|left, right| left.title.to_lowercase().cmp(&right.title.to_lowercase()));
    templates.extend(user);
    Ok(templates)
}

pub fn list_prompt_templates() -> Result<Vec<PromptTemplate>> {
    prompt_templates_in(&crate::config_root())
}

fn save_prompt_template_in(
    root: &Path,
    id: Option<&str>,
    title: &str,
    description: &str,
    content: &str,
) -> Result<PromptTemplate> {
    let title = truncate(title, 120);
    if title.is_empty() {
        bail!("template title is empty");
    }
    let content = content.trim();
    if content.is_empty() {
        bail!("template content is empty");
    }
    if id.is_some_and(|value| value.starts_with("builtin-")) {
        bail!("built-in templates cannot be edited");
    }
    let mut file: PromptFile = read_json(&prompt_file(root))?;
    let updated_at = now_millis();
    let saved = if let Some(id) = id {
        if let Some(existing) = file.templates.iter_mut().find(|template| template.id == id) {
            existing.title = title.clone();
            existing.description = truncate(description, 400);
            existing.content = content.to_string();
            existing.builtin = false;
            existing.updated_at = updated_at;
            existing.clone()
        } else {
            let template = PromptTemplate {
                id: format!("user-{}-{updated_at}", slug(&title)),
                title,
                description: truncate(description, 400),
                content: content.to_string(),
                builtin: false,
                updated_at,
            };
            file.templates.push(template.clone());
            template
        }
    } else {
        let template = PromptTemplate {
            id: format!("user-{}-{updated_at}", slug(&title)),
            title,
            description: truncate(description, 400),
            content: content.to_string(),
            builtin: false,
            updated_at,
        };
        file.templates.push(template.clone());
        template
    };
    write_json(&prompt_file(root), &file)?;
    Ok(saved)
}

pub fn save_prompt_template(
    id: Option<&str>,
    title: &str,
    description: &str,
    content: &str,
) -> Result<PromptTemplate> {
    save_prompt_template_in(&crate::config_root(), id, title, description, content)
}

fn delete_prompt_template_in(root: &Path, id: &str) -> Result<bool> {
    if id.starts_with("builtin-") {
        bail!("built-in templates cannot be deleted");
    }
    let mut file: PromptFile = read_json(&prompt_file(root))?;
    let before = file.templates.len();
    file.templates.retain(|template| template.id != id);
    if file.templates.len() == before {
        return Ok(false);
    }
    write_json(&prompt_file(root), &file)?;
    Ok(true)
}

pub fn delete_prompt_template(id: &str) -> Result<bool> {
    delete_prompt_template_in(&crate::config_root(), id)
}

fn normalized_settings(mut settings: WorkflowSettings) -> WorkflowSettings {
    if !matches!(settings.effort.as_str(), "off" | "low" | "high" | "max") {
        settings.effort = "high".into();
    }
    if !matches!(
        settings.permission.as_str(),
        "read-only" | "workspace-write" | "accept-edits"
    ) {
        // Full Access is never persisted or granted by a reusable preset.
        settings.permission = "workspace-write".into();
    }
    settings
}

fn list_workflow_presets_in(root: &Path) -> Result<Vec<WorkflowPreset>> {
    let file: PresetFile = read_json(&preset_file(root))?;
    let mut presets = file.presets;
    presets.sort_by(|left, right| left.name.to_lowercase().cmp(&right.name.to_lowercase()));
    Ok(presets)
}

pub fn list_workflow_presets() -> Result<Vec<WorkflowPreset>> {
    list_workflow_presets_in(&crate::config_root())
}

fn save_workflow_preset_in(
    root: &Path,
    id: Option<&str>,
    name: &str,
    description: &str,
    prompt: &str,
    settings: WorkflowSettings,
) -> Result<WorkflowPreset> {
    let name = truncate(name, 120);
    if name.is_empty() {
        bail!("preset name is empty");
    }
    let mut file: PresetFile = read_json(&preset_file(root))?;
    let updated_at = now_millis();
    let settings = normalized_settings(settings);
    let saved = if let Some(id) = id {
        if let Some(existing) = file.presets.iter_mut().find(|preset| preset.id == id) {
            existing.name = name;
            existing.description = truncate(description, 500);
            existing.prompt = prompt.to_string();
            existing.settings = settings;
            existing.updated_at = updated_at;
            existing.clone()
        } else {
            let preset = WorkflowPreset {
                id: format!("preset-{}-{updated_at}", slug(&name)),
                name,
                description: truncate(description, 500),
                prompt: prompt.to_string(),
                settings,
                updated_at,
            };
            file.presets.push(preset.clone());
            preset
        }
    } else {
        let preset = WorkflowPreset {
            id: format!("preset-{}-{updated_at}", slug(&name)),
            name,
            description: truncate(description, 500),
            prompt: prompt.to_string(),
            settings,
            updated_at,
        };
        file.presets.push(preset.clone());
        preset
    };
    write_json(&preset_file(root), &file)?;
    Ok(saved)
}

pub fn save_workflow_preset(
    id: Option<&str>,
    name: &str,
    description: &str,
    prompt: &str,
    settings: WorkflowSettings,
) -> Result<WorkflowPreset> {
    save_workflow_preset_in(&crate::config_root(), id, name, description, prompt, settings)
}

fn delete_workflow_preset_in(root: &Path, id: &str) -> Result<bool> {
    let mut file: PresetFile = read_json(&preset_file(root))?;
    let before = file.presets.len();
    file.presets.retain(|preset| preset.id != id);
    if file.presets.len() == before {
        return Ok(false);
    }
    write_json(&preset_file(root), &file)?;
    Ok(true)
}

pub fn delete_workflow_preset(id: &str) -> Result<bool> {
    delete_workflow_preset_in(&crate::config_root(), id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_templates_include_builtins_and_user_entries() {
        let root = tempfile::tempdir().unwrap();
        let templates = prompt_templates_in(root.path()).unwrap();
        assert_eq!(templates.iter().filter(|template| template.builtin).count(), 3);
        let saved = save_prompt_template_in(root.path(), None, "My prompt", "desc", "do the thing").unwrap();
        assert!(saved.id.starts_with("user-my-prompt-"));
        assert_eq!(prompt_templates_in(root.path()).unwrap().len(), 4);
        let updated = save_prompt_template_in(root.path(), Some(&saved.id), "My prompt 2", "", "new body").unwrap();
        assert_eq!(updated.content, "new body");
        assert!(delete_prompt_template_in(root.path(), &saved.id).unwrap());
        assert!(delete_prompt_template_in(root.path(), "builtin-task-brief").is_err());
    }

    #[test]
    fn workflow_presets_persist_and_never_grant_full_access() {
        let root = tempfile::tempdir().unwrap();
        let preset = save_workflow_preset_in(
            root.path(),
            None,
            "Review workflow",
            "docs and web",
            "review this",
            WorkflowSettings {
                effort: "max".into(),
                teamwork: true,
                orchestrator: false,
                plan: true,
                permission: "full-access".into(),
                web: true,
                documents: true,
            },
        )
        .unwrap();
        assert_eq!(preset.settings.permission, "workspace-write");
        let presets = list_workflow_presets_in(root.path()).unwrap();
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].prompt, "review this");
        assert!(delete_workflow_preset_in(root.path(), &preset.id).unwrap());
        assert!(list_workflow_presets_in(root.path()).unwrap().is_empty());
    }
}
