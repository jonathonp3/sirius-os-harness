//! Local model comparison.
//!
//! llama.cpp serves one model per process, so comparison switches the selected
//! model, runs the same prompt directly against the local OpenAI-compatible
//! endpoint, and restores the original selection at the end.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelCompareSide {
    pub path: String,
    pub alias: String,
    pub quant: Option<String>,
    pub architecture: Option<String>,
    pub size: u64,
    pub content: String,
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub wall_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelCompareResult {
    pub prompt: String,
    pub max_tokens: u32,
    pub left: ModelCompareSide,
    pub right: ModelCompareSide,
    pub original_restored: bool,
    pub restore_error: Option<String>,
}

fn helper_path() -> Result<PathBuf> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .context("HOME is not set")?;
    Ok(home.join(".local/bin/sirius-harness-modelctl"))
}

async fn modelctl_json(args: &[&str]) -> Result<Value> {
    let helper = helper_path()?;
    if !helper.is_file() {
        bail!("sirius-harness-modelctl is not installed at {}", helper.display());
    }
    let output = tokio::process::Command::new(&helper)
        .args(args)
        .output()
        .await
        .with_context(|| format!("running {}", helper.display()))?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        bail!(
            "modelctl {} failed: {}",
            args.join(" "),
            if message.is_empty() { stdout } else { message }
        );
    }
    serde_json::from_slice(&output.stdout).with_context(|| format!("parsing modelctl {} output", args.join(" ")))
}

struct ModelMeta {
    alias: String,
    quant: Option<String>,
    architecture: Option<String>,
    size: u64,
}

fn model_meta(details: &Value) -> ModelMeta {
    ModelMeta {
        alias: details
            .get("alias")
            .and_then(Value::as_str)
            .or_else(|| details.get("name").and_then(Value::as_str))
            .unwrap_or("model")
            .to_string(),
        quant: details.get("quant").and_then(Value::as_str).map(str::to_string),
        architecture: details.get("architecture").and_then(Value::as_str).map(str::to_string),
        size: details.get("size").and_then(Value::as_u64).unwrap_or(0),
    }
}

async fn complete(alias: &str, prompt: &str, max_tokens: u32) -> Result<(String, Option<u64>, Option<u64>, u64)> {
    let client = crate::llm::Client::new("http://127.0.0.1:8080", alias, None, false)?;
    let messages = vec![crate::llm::Message::user(prompt)];
    let mut on_delta = |_reasoning: bool, _text: &str| {};
    let started = Instant::now();
    let turn = client
        .complete(
            &messages,
            &[],
            max_tokens,
            0.0,
            false,
            None,
            None,
            None,
            &mut on_delta,
        )
        .await?;
    Ok((
        turn.content,
        turn.usage.as_ref().map(|usage| usage.prompt_tokens),
        turn.usage.as_ref().map(|usage| usage.completion_tokens),
        started.elapsed().as_millis() as u64,
    ))
}

async fn compare_side(
    path: &str,
    details: &Value,
    prompt: &str,
    max_tokens: u32,
) -> Result<ModelCompareSide> {
    modelctl_json(&["select", path]).await?;
    let meta = model_meta(details);
    let (content, prompt_tokens, completion_tokens, wall_ms) = complete(&meta.alias, prompt, max_tokens).await?;
    Ok(ModelCompareSide {
        path: path.to_string(),
        alias: meta.alias,
        quant: meta.quant,
        architecture: meta.architecture,
        size: meta.size,
        content,
        prompt_tokens,
        completion_tokens,
        wall_ms,
    })
}

async fn restore_selection(original: &Option<Vec<u8>>) -> Result<()> {
    let selected = crate::config_root().join("selected-model.json");
    if let Some(bytes) = original {
        tokio::fs::write(&selected, bytes)
            .await
            .with_context(|| format!("restoring {}", selected.display()))?;
    } else {
        let _ = tokio::fs::remove_file(&selected).await;
    }
    modelctl_json(&["restart"]).await.context("restarting original model")?;
    Ok(())
}

pub async fn compare_models(
    left_path: &str,
    right_path: &str,
    prompt: &str,
    max_tokens: Option<u32>,
) -> Result<ModelCompareResult> {
    if left_path.trim().is_empty() || right_path.trim().is_empty() {
        bail!("two models are required");
    }
    if left_path == right_path {
        bail!("choose two different models");
    }
    let prompt = prompt.trim();
    if prompt.is_empty() {
        bail!("prompt is empty");
    }
    let max_tokens = max_tokens.unwrap_or(512).clamp(16, 4096);
    let selected = crate::config_root().join("selected-model.json");
    let original = tokio::fs::read(&selected).await.ok();
    let result = async {
        let left_details = modelctl_json(&["details", left_path]).await?;
        let right_details = modelctl_json(&["details", right_path]).await?;
        let left = compare_side(left_path, &left_details, prompt, max_tokens).await?;
        let right = compare_side(right_path, &right_details, prompt, max_tokens).await?;
        Ok::<(ModelCompareSide, ModelCompareSide), anyhow::Error>((left, right))
    }
    .await;
    let restore = restore_selection(&original).await;
    match result {
        Ok((left, right)) => Ok(ModelCompareResult {
            prompt: prompt.to_string(),
            max_tokens,
            left,
            right,
            original_restored: restore.is_ok(),
            restore_error: restore.err().map(|error| format!("{error:#}")),
        }),
        Err(error) => match restore {
            Ok(()) => Err(error),
            Err(restore_error) => bail!(
                "{error:#}; additionally failed to restore the original model: {restore_error:#}"
            ),
        },
    }
}
