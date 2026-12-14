//! Git-backed workspace checkpoints for undo.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

fn snapshot_file(data_dir: &Path, session_id: &str) -> PathBuf {
    data_dir
        .join("snapshots")
        .join(format!("{session_id}.jsonl"))
}

async fn git(workspace: &Path, args: &[&str]) -> Result<std::process::Output> {
    tokio::process::Command::new("git")
        .arg("-C")
        .arg(workspace)
        .args(args)
        .kill_on_drop(true)
        .output()
        .await
        .with_context(|| format!("running git {}", args.join(" ")))
}

/// Capture a stash object for the current worktree without changing the index.
/// Returns true when a snapshot was recorded.
pub async fn capture(workspace: &Path, data_dir: &Path, session_id: &str) -> Result<bool> {
    let output = git(workspace, &["stash", "create"]).await?;
    if !output.status.success() {
        return Ok(false);
    }
    let mut hash = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if hash.is_empty() {
        // A clean worktree has no stash object. Keep a commit object for HEAD's
        // tree so Undo can still restore the pre-turn state.
        let head = git(workspace, &["rev-parse", "HEAD"]).await?;
        if !head.status.success() {
            return Ok(false);
        }
        let head = String::from_utf8_lossy(&head.stdout).trim().to_string();
        let tree = git(workspace, &["rev-parse", "HEAD^{tree}"]).await?;
        if !tree.status.success() {
            return Ok(false);
        }
        let tree = String::from_utf8_lossy(&tree.stdout).trim().to_string();
        let commit = git(
            workspace,
            &["commit-tree", &tree, "-p", &head, "-m", "harness snapshot"],
        )
        .await?;
        if !commit.status.success() {
            return Ok(false);
        }
        hash = String::from_utf8_lossy(&commit.stdout).trim().to_string();
    }
    if hash.is_empty() {
        return Ok(false);
    }
    let file = snapshot_file(data_dir, session_id);
    if let Some(parent) = file.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let line = serde_json::json!({
        "hash": hash,
        "time": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0)
    });
    use tokio::io::AsyncWriteExt;
    let mut handle = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
        .await?;
    handle.write_all(format!("{line}\n").as_bytes()).await?;
    Ok(true)
}

/// Restore tracked files to the most recent checkpoint and consume that entry.
/// Untracked files and external side effects are not reverted.
pub async fn restore_last(workspace: &Path, data_dir: &Path, session_id: &str) -> Result<String> {
    let file = snapshot_file(data_dir, session_id);
    let text = tokio::fs::read_to_string(&file)
        .await
        .with_context(|| "no snapshot for this session; send a message first")?;
    let mut lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let Some(last) = lines.pop() else {
        bail!("no snapshot for this session");
    };
    let value: serde_json::Value = serde_json::from_str(last).context("invalid snapshot entry")?;
    let hash = value
        .get("hash")
        .and_then(serde_json::Value::as_str)
        .context("snapshot has no hash")?
        .to_string();
    let output = git(
        workspace,
        &["restore", "--source", &hash, "--worktree", "--", "."],
    )
    .await?;
    if !output.status.success() {
        bail!(
            "git restore failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let body = if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    };
    tokio::fs::write(&file, body).await?;
    Ok(format!(
        "restored tracked files to checkpoint {}",
        &hash[..hash.len().min(12)]
    ))
}

#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod snapshot_tests;
