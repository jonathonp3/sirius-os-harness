//! Run an agent in an isolated git worktree, then validate what it produced.
//!
//! The runner never commits to main or merges. It refuses a dirty checkout
//! unless explicitly allowed, creates `agent/<task>` in `~/agent-worktrees`,
//! runs the agent with a sandboxed shell (only that worktree is writable), and
//! checks the branch, commits, artifacts and tests before reporting. With
//! `--push`/`--pr` it publishes the validated branch or opens a draft PR; both
//! are opt-in and never touch main.

use anyhow::{bail, Context, Result};
use clap::Parser;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Parser)]
#[command(
    name = "sirius-runner",
    about = "Run an agent in an isolated worktree and validate the result",
    version
)]
struct Cli {
    /// Repository to work on (defaults to the current directory).
    #[arg(long)]
    repo: Option<PathBuf>,

    /// Short task slug; becomes agent/<slug>-<timestamp>.
    #[arg(long)]
    task: String,

    /// Test command to run inside the worktree before reporting success.
    #[arg(long)]
    test: Option<String>,

    /// Allow starting from a checkout with uncommitted changes. The changes are
    /// excluded from the branch and the checkout is left untouched.
    #[arg(long)]
    allow_dirty: bool,

    /// Refuse to start unless this file exists in the source checkout.
    /// Repeat for multiple required files.
    #[arg(long = "require-file", value_name = "PATH")]
    require_files: Vec<PathBuf>,

    /// Refuse to start unless README.md contains this text (wrong-repo guard).
    #[arg(long)]
    require_text: Option<String>,

    /// Push the validated branch to origin after validation. Never pushes main.
    #[arg(long)]
    push: bool,

    /// Open a draft GitHub pull request after pushing (implies --push).
    #[arg(long)]
    pr: bool,

    /// Draft PR title. Defaults to "Agent: <task>".
    #[arg(long)]
    pr_title: Option<String>,

    /// The agent command, after `--`.
    #[arg(last = true, required = true, num_args = 1..)]
    command: Vec<String>,
}

fn git(args: &[String], cwd: &Path) -> Result<std::process::Output> {
    Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .with_context(|| format!("running git {}", args.join(" ")))
}

fn git_ok(args: &[String], cwd: &Path) -> Result<String> {
    let output = git(args, cwd)?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn require_project(root: &Path, files: &[PathBuf], text: Option<&str>) -> Result<()> {
    for path in files {
        let target = root.join(path);
        if !target.is_file() {
            bail!(
                "required project file is missing: {} (is --repo pointing at the right checkout?)",
                target.display()
            );
        }
    }
    if let Some(text) = text {
        let readme = std::fs::read_to_string(root.join("README.md")).unwrap_or_default();
        if !readme.contains(text) {
            bail!("README.md does not contain `{text}`; refusing to run in the wrong repository");
        }
    }
    Ok(())
}

fn toplevel(path: &Path) -> Result<PathBuf> {
    let output = git(&["rev-parse".into(), "--show-toplevel".into()], path)?;
    if !output.status.success() {
        bail!("{} is not a git repository", path.display());
    }
    Ok(PathBuf::from(
        String::from_utf8_lossy(&output.stdout).trim().to_string(),
    ))
}

fn in_progress(root: &Path) -> Result<Vec<String>> {
    let common = git_ok(
        &[
            "rev-parse".into(),
            "--path-format=absolute".into(),
            "--git-common-dir".into(),
        ],
        root,
    )?;
    let common = PathBuf::from(common);
    let markers = [
        ("MERGE_HEAD", "merge"),
        ("REBASE_HEAD", "rebase"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
        ("BISECT_LOG", "bisect"),
    ];
    let mut found: Vec<String> = markers
        .iter()
        .filter(|(file, _)| common.join(file).exists())
        .map(|(_, name)| name.to_string())
        .collect();
    for (directory, name) in [("rebase-merge", "rebase"), ("rebase-apply", "rebase")] {
        if common.join(directory).is_dir() {
            found.push(name.to_string());
        }
    }
    found.sort();
    found.dedup();
    Ok(found)
}

fn default_ref(root: &Path) -> Result<String> {
    if let Ok(reference) = git_ok(
        &["symbolic-ref".into(), "refs/remotes/origin/HEAD".into()],
        root,
    ) {
        if let Some(name) = reference.strip_prefix("refs/remotes/") {
            return Ok(name.to_string());
        }
    }
    for candidate in ["origin/main", "origin/master", "main", "master"] {
        if git_ok(
            &[
                "rev-parse".into(),
                "--verify".into(),
                "--quiet".into(),
                candidate.into(),
            ],
            root,
        )
        .is_ok()
        {
            return Ok(candidate.to_string());
        }
    }
    Ok("HEAD".to_string())
}

fn github_slug(remote: &str) -> Option<String> {
    let remote = remote.trim().trim_end_matches('/');
    let rest = remote
        .strip_prefix("git@github.com:")
        .or_else(|| remote.strip_prefix("ssh://git@github.com/"))
        .or_else(|| remote.strip_prefix("https://github.com/"))
        .or_else(|| remote.strip_prefix("http://github.com/"))?;
    let rest = rest.trim_end_matches(".git").trim_matches('/');
    let mut parts = rest.split('/');
    let owner = parts.next()?;
    let repo = parts.next()?;
    if owner.is_empty() || repo.is_empty() || parts.next().is_some() {
        return None;
    }
    Some(format!("{owner}/{repo}"))
}

fn publish(
    root: &Path,
    worktree: &Path,
    branch: &str,
    base: &str,
    task: &str,
    commit_count: usize,
    diff: &str,
    test_command: Option<&str>,
    pr_title: Option<&str>,
    push: bool,
    pr: bool,
) -> Result<()> {
    if !push && !pr {
        return Ok(());
    }
    let remote = git_ok(&["remote".into(), "get-url".into(), "origin".into()], root)
        .context("--push/--pr require an `origin` remote")?;
    let slug = github_slug(&remote);
    if pr {
        let slug = slug
            .as_deref()
            .with_context(|| format!("origin is not a GitHub remote: {remote}"))?;
        let status = Command::new("gh")
            .args(["auth", "status"])
            .status()
            .context("gh is not installed; install GitHub CLI or use --push")?;
        if !status.success() {
            bail!("gh is not authenticated; run `gh auth login` first");
        }
        let base_name = base.strip_prefix("origin/").unwrap_or(base);
        let title = pr_title
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("Agent: {task}"));
        let tests = test_command.unwrap_or("(not configured)");
        let body = format!(
            "## Task\n\n{task}\n\n## Validation\n\n- Base: `{base_name}`\n- Commits: {commit_count}\n- Tests: `{tests}` passed\n\n```text\n{diff}\n```\n\nThis is a draft PR from a sandboxed local-agent run. Review before merging; nothing was auto-merged.\n"
        );

        let pushed = Command::new("git")
            .args(["push", &remote, &format!("HEAD:refs/heads/{branch}")])
            .current_dir(worktree)
            .output()
            .context("pushing the agent branch")?;
        if !pushed.status.success() {
            bail!(
                "pushing {branch} failed: {}",
                String::from_utf8_lossy(&pushed.stderr).trim()
            );
        }
        println!("RUNNER: pushed  {branch} -> {slug}");

        let created = Command::new("gh")
            .args([
                "pr", "create", "--repo", slug, "--draft", "--base", base_name, "--head", branch,
                "--title", &title, "--body", &body,
            ])
            .current_dir(worktree)
            .output()
            .context("creating the draft pull request")?;
        if !created.status.success() {
            bail!(
                "branch {branch} was pushed, but creating the draft PR failed: {}",
                String::from_utf8_lossy(&created.stderr).trim()
            );
        }
        println!(
            "RUNNER: draft PR {}",
            String::from_utf8_lossy(&created.stdout).trim()
        );
        return Ok(());
    }

    // --push without --pr: publish the branch only. The remote may be a fork or
    // a local mirror; main is still never the destination.
    let pushed = Command::new("git")
        .args(["push", &remote, &format!("HEAD:refs/heads/{branch}")])
        .current_dir(worktree)
        .output()
        .context("pushing the agent branch")?;
    if !pushed.status.success() {
        bail!(
            "pushing {branch} failed: {}",
            String::from_utf8_lossy(&pushed.stderr).trim()
        );
    }
    println!("RUNNER: pushed  {branch} -> {}", slug.unwrap_or(remote));
    Ok(())
}

fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 41
        && slug
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn artifact_path(path: &str) -> bool {
    path.split('/').any(|segment| {
        matches!(
            segment,
            "target"
                | "node_modules"
                | ".venv"
                | "__pycache__"
                | ".pytest_cache"
                | "site-packages"
                | ".agent-children"
                | ".agent-questions"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::{complete_marker, require_project};
    use std::path::PathBuf;

    #[test]
    fn project_preflight_rejects_the_wrong_repo() {
        let root = std::env::temp_dir().join(format!("runner-project-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("README.md"), "Sober Shader Manager\n").unwrap();
        assert!(require_project(
            &root,
            &[PathBuf::from("docs/SPEC.md")],
            Some("Sirius OS Audio")
        )
        .is_err());
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("docs/SPEC.md"), "spec").unwrap();
        assert!(require_project(
            &root,
            &[PathBuf::from("docs/SPEC.md")],
            Some("Sober Shader")
        )
        .is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_complete_child_markers_are_integrated() {
        assert!(complete_marker(
            "{\"state\":\"complete\",\"task_id\":\"t1\"}"
        ));
        assert!(!complete_marker(
            "{\"state\":\"failed\",\"task_id\":\"t1\"}"
        ));
        assert!(!complete_marker("not json"));
    }

    use super::*;

    #[test]
    fn parses_github_remotes() {
        assert_eq!(
            github_slug("git@github.com:owner/repo.git").as_deref(),
            Some("owner/repo")
        );
        assert_eq!(
            github_slug("https://github.com/owner/repo.git").as_deref(),
            Some("owner/repo")
        );
        assert_eq!(
            github_slug("ssh://git@github.com/owner/repo").as_deref(),
            Some("owner/repo")
        );
        assert_eq!(github_slug("/var/home/jonathon/repo"), None);
        assert_eq!(github_slug("git@example.com:owner/repo.git"), None);
    }

    #[test]
    fn accepts_safe_slugs_and_rejects_the_rest() {
        assert!(valid_slug("fix-parser"));
        assert!(valid_slug("a1"));
        assert!(!valid_slug("Fix Parser"));
        assert!(!valid_slug("-leading"));
        assert!(!valid_slug(""));
        assert!(!valid_slug(&"x".repeat(42)));
    }

    #[test]
    fn spots_committed_build_artifacts() {
        assert!(artifact_path("target/debug/app"));
        assert!(artifact_path("web/node_modules/left-pad/index.js"));
        assert!(artifact_path(".venv/lib/site-packages/x.py"));
        assert!(!artifact_path("src/math.rs"));
        assert!(!artifact_path("docs/target.md"));
    }
}

fn run_tests(root: &Path, command: &str) -> Result<bool> {
    println!("RUNNER: tests: {command}");
    let status = Command::new("bash")
        .arg("-lc")
        .arg(command)
        .current_dir(root)
        .status()
        .context("running the test command")?;
    Ok(status.success())
}

/// Merge every `agent/child-*` branch produced by engine child workspaces into
/// the runner branch. Conflicts abort integration and leave everything in
/// place for a human.
fn complete_marker(text: &str) -> bool {
    text.contains("\"state\":\"complete\"")
}

fn find_questions(workspace: &Path, child_root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let directories = [child_root.to_path_buf()];
    for directory in directories {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.join(".agent-questions").is_dir() {
                if let Ok(questions) = std::fs::read_dir(path.join(".agent-questions")) {
                    found.extend(questions.flatten().map(|entry| entry.path()));
                }
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(workspace.join(".agent-questions")) {
        found.extend(entries.flatten().map(|entry| entry.path()));
    }
    found
}

fn integrate_children(workspace: &Path, child_root: &Path) -> Result<Vec<String>> {
    let mut integrated = Vec::new();
    if !child_root.is_dir() {
        return Ok(integrated);
    }
    let mut children: Vec<PathBuf> = std::fs::read_dir(child_root)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_dir())
        .collect();
    // Newest first: when a retry reuses a branch name, the latest complete
    // attempt wins and the superseded one is left untouched.
    children.sort_by_key(|path| {
        std::cmp::Reverse(
            std::fs::metadata(path)
                .and_then(|metadata| metadata.modified())
                .ok(),
        )
    });
    let mut seen_branches = HashSet::new();
    for child in children {
        if git(&["rev-parse".into(), "--git-dir".into()], &child)
            .map(|output| !output.status.success())
            .unwrap_or(true)
        {
            continue;
        }
        let branch = git_ok(&["branch".into(), "--show-current".into()], &child)?;
        let marker = std::fs::read_to_string(child.join(".agent-result.json")).ok();
        if let Some(marker) = marker {
            if !complete_marker(&marker) {
                println!(
                    "RUNNER: skipping failed child {} ({branch})",
                    child
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("?")
                );
                continue;
            }
        }
        if !seen_branches.insert(branch.clone()) {
            println!("RUNNER: skipping superseded child {branch}");
            continue;
        }
        if branch.is_empty() || branch == "main" || branch == "master" {
            bail!(
                "child workspace {} is on `{branch}`; a child must commit on a task branch",
                child.display()
            );
        }
        if git(
            &[
                "merge-base".into(),
                "--is-ancestor".into(),
                branch.clone(),
                "HEAD".into(),
            ],
            workspace,
        )
        .map(|output| output.status.success())
        .unwrap_or(false)
        {
            println!("RUNNER: skipping already integrated child {branch}");
            continue;
        }
        let tree = git_ok(
            &[
                "ls-tree".into(),
                "-r".into(),
                "--name-only".into(),
                "HEAD".into(),
            ],
            &child,
        )?;
        let artifacts: Vec<&str> = tree
            .lines()
            .filter(|path| artifact_path(path.trim()))
            .collect();
        if !artifacts.is_empty() {
            bail!(
                "child {branch} committed build artifacts: {}",
                artifacts.join(", ")
            );
        }
        let parent_head = git_ok(&["rev-parse".into(), "HEAD".into()], workspace)?;
        let ahead = git_ok(
            &[
                "rev-list".into(),
                "--count".into(),
                "HEAD".into(),
                "--not".into(),
                parent_head.clone(),
            ],
            &child,
        )?;
        if ahead.trim() == "0" {
            bail!("child {branch} produced no commits; its work is missing");
        }
        let dirty = git_ok(&["status".into(), "--porcelain".into()], &child)?;
        let modified = dirty
            .lines()
            .filter(|line| !line.trim().is_empty() && !line.starts_with("??"))
            .count();
        if modified > 0 {
            bail!("child {branch} still has {modified} uncommitted tracked change(s)");
        }
        let fetch = git(
            &[
                "fetch".into(),
                child.to_string_lossy().to_string(),
                format!("+refs/heads/{branch}:refs/heads/{branch}"),
            ],
            workspace,
        )?;
        if !fetch.status.success() {
            bail!(
                "fetching {branch} failed: {}",
                String::from_utf8_lossy(&fetch.stderr).trim()
            );
        }
        let merge = git(
            &[
                "merge".into(),
                "--no-ff".into(),
                "--no-edit".into(),
                "-m".into(),
                format!("integrate {branch}"),
                branch.clone(),
            ],
            workspace,
        )?;
        if !merge.status.success() {
            let conflicts = git_ok(
                &[
                    "diff".into(),
                    "--name-only".into(),
                    "--diff-filter=U".into(),
                ],
                workspace,
            )
            .unwrap_or_default();
            let _ = git(&["merge".into(), "--abort".into()], workspace);
            bail!(
                "merging {branch} conflicted in: {} (both branches kept)",
                if conflicts.trim().is_empty() {
                    "unknown files".to_string()
                } else {
                    conflicts.replace('\n', ", ")
                }
            );
        }
        integrated.push(branch);
    }
    Ok(integrated)
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    if !valid_slug(&cli.task) {
        bail!("--task must be a lowercase slug: letters, digits, hyphens (max 41 chars)");
    }
    let start = cli.repo.clone().unwrap_or(std::env::current_dir()?);
    let root = toplevel(&start)?;
    require_project(&root, &cli.require_files, cli.require_text.as_deref())?;

    let blocked = in_progress(&root)?;
    if !blocked.is_empty() {
        bail!(
            "checkout has an unfinished {}; finish or abort it first",
            blocked.join("/")
        );
    }
    let branch = git_ok(&["branch".into(), "--show-current".into()], &root)?;
    if branch.is_empty() {
        bail!("checkout is on a detached HEAD; switch to a branch first");
    }
    let dirty = git_ok(&["status".into(), "--porcelain".into()], &root)?
        .lines()
        .filter(|line| !line.trim().is_empty())
        .count();
    if dirty > 0 && !cli.allow_dirty {
        bail!(
            "checkout has {dirty} uncommitted change(s); commit, stash or pass --allow-dirty (the checkout is never modified)"
        );
    }
    if dirty > 0 {
        println!("RUNNER: WARNING: {dirty} uncommitted change(s) excluded from the branch; the checkout is left untouched");
    }

    if git_ok(&["remote".into()], &root)?
        .lines()
        .any(|r| r == "origin")
    {
        if let Err(error) = git(&["fetch".into(), "origin".into()], &root) {
            println!("RUNNER: WARNING: git fetch failed ({error}); using existing refs");
        }
    }
    let base = default_ref(&root)?;

    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let branch = format!("agent/{}-{stamp}", cli.task);
    let repo_name = root
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "repo".to_string());
    let home = std::env::var("HOME").context("HOME is not set")?;
    let worktree = PathBuf::from(home)
        .join("agent-worktrees")
        .join(repo_name)
        .join(format!("{}-{stamp}", cli.task));
    if worktree.exists() {
        bail!("workspace path already exists: {}", worktree.display());
    }

    println!("RUNNER: repo      {}", root.display());
    println!("RUNNER: base      {base}");
    println!("RUNNER: branch    {branch}");
    println!("RUNNER: workspace {}", worktree.display());
    // A linked worktree would keep its admin files in the original .git, which
    // the sandbox makes read-only, so the agent could not commit. A shared
    // clone keeps every git write inside the workspace.
    git_ok(
        &[
            "clone".into(),
            "--shared".into(),
            "--quiet".into(),
            root.to_string_lossy().to_string(),
            worktree.to_string_lossy().to_string(),
        ],
        &root,
    )?;
    git_ok(
        &["checkout".into(), "-B".into(), branch.clone(), base.clone()],
        &worktree,
    )?;
    for key in ["user.name", "user.email"] {
        if let Ok(value) = git_ok(&["config".into(), key.into()], &root) {
            if !value.is_empty() {
                let _ = git_ok(&["config".into(), key.into(), value], &worktree);
            }
        }
    }

    let mut agent = Command::new(&cli.command[0]);
    agent
        .args(&cli.command[1..])
        .current_dir(&worktree)
        .env("HARNESS_WORKSPACE", &worktree)
        .env("HARNESS_BASH_SANDBOX", "1")
        .env(
            "HARNESS_CHILD_WORKSPACES",
            worktree
                .join(".agent-children")
                .to_string_lossy()
                .to_string(),
        )
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    if let Some(test) = &cli.test {
        agent.env("HARNESS_TEST_COMMAND", test);
    }
    let status = agent.status().context("spawning the agent command")?;
    if !status.success() {
        println!("RUNNER: WARNING: agent exited with {status}; validating what it left behind");
    }

    let child_root = worktree.join(".agent-children");
    let questions = find_questions(&worktree, &child_root);
    if !questions.is_empty() {
        println!();
        println!("RUNNER: NEEDS INPUT");
        for question in &questions {
            match std::fs::read_to_string(question) {
                Ok(text) => println!("  {}: {}", question.display(), text.trim()),
                Err(error) => println!("  {}: {error}", question.display()),
            }
        }
        println!(
            "  answer the question, then rerun or resume; workspace kept: {}",
            worktree.display()
        );
        bail!("agent requested input");
    }
    let orchestrator = cli.command.iter().any(|arg| arg == "--mode=orchestrator")
        || cli
            .command
            .windows(2)
            .any(|pair| pair[0] == "--mode" && pair[1] == "orchestrator");
    let child_count = std::fs::read_dir(&child_root)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.path().is_dir())
                .count()
        })
        .unwrap_or(0);
    if orchestrator && child_count == 0 {
        bail!(
            "orchestrator run produced no child workspaces; delegation is required. The coordinator must call the subagent tool"
        );
    }
    let integrated = integrate_children(&worktree, &child_root)?;
    if !integrated.is_empty() {
        println!(
            "RUNNER: integrated {} child branch(es): {}",
            integrated.len(),
            integrated.join(", ")
        );
    }

    let mut failures: Vec<String> = Vec::new();
    let current = git_ok(&["branch".into(), "--show-current".into()], &worktree)?;
    if current != branch {
        failures.push(format!("workspace is on `{current}`, expected `{branch}`"));
    }
    let commits = git_ok(
        &["log".into(), "--oneline".into(), format!("{base}..HEAD")],
        &worktree,
    )?;
    let commit_count = commits
        .lines()
        .filter(|line| !line.trim().is_empty())
        .count();
    if commit_count == 0 {
        failures.push("no commits on the agent branch".to_string());
    }
    let changed = git_ok(
        &["diff".into(), "--name-only".into(), format!("{base}..HEAD")],
        &worktree,
    )?;
    let artifacts: Vec<&str> = changed
        .lines()
        .filter(|line| artifact_path(line.trim()))
        .collect();
    if !artifacts.is_empty() {
        failures.push(format!(
            "build artifacts were committed: {}",
            artifacts.join(", ")
        ));
    }
    let status_lines = git_ok(&["status".into(), "--porcelain".into()], &worktree)?;
    let modified = status_lines
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with("??"))
        .count();
    if modified > 0 {
        failures.push(format!("{modified} uncommitted tracked change(s) remain"));
    }
    let untracked = status_lines
        .lines()
        .filter(|line| line.starts_with("??"))
        .count();

    let tests_passed = match &cli.test {
        Some(command) => run_tests(&worktree, command)?,
        None => true,
    };
    if !tests_passed {
        failures.push("the test command failed".to_string());
    }

    println!();
    println!("RUNNER: commits  {commit_count} ahead of {base}");
    for line in commits.lines().take(20) {
        println!("  {line}");
    }
    let diff = git_ok(
        &["diff".into(), "--stat".into(), format!("{base}...HEAD")],
        &worktree,
    )?;
    if !diff.trim().is_empty() {
        println!("RUNNER: diffstat");
        println!("{diff}");
    }
    if untracked > 0 {
        println!(
            "RUNNER: note: {untracked} untracked file(s) (likely build output, not committed)"
        );
    }

    if !failures.is_empty() {
        println!();
        println!("RUNNER: FAILED");
        for failure in &failures {
            println!("  - {failure}");
        }
        println!("  workspace kept for review: {}", worktree.display());
        bail!("validation failed with {} issue(s)", failures.len());
    }

    if cli.push || cli.pr {
        publish(
            &root,
            &worktree,
            &branch,
            &base,
            &cli.task,
            commit_count,
            &diff,
            cli.test.as_deref(),
            cli.pr_title.as_deref(),
            cli.push || cli.pr,
            cli.pr,
        )?;
    }
    if !integrated.is_empty() {
        let _ = std::fs::remove_dir_all(&child_root);
    }
    println!();
    println!("RUNNER: OK");
    println!("  branch   {branch}");
    println!("  workspace {}", worktree.display());
    println!(
        "  next     git -C {} fetch {} {branch}:{branch} && git -C {} merge --ff-only {branch}",
        root.display(),
        worktree.display(),
        root.display()
    );
    println!("  cleanup  rm -rf {}", worktree.display());
    Ok(())
}
