#!/usr/bin/env python3
"""Isolated worktrees for safe repository work.

The tool only creates, inspects and removes worktrees. It never commits,
pushes, merges, resets, cleans or deletes branches, so a mistake cannot cost
the user their checkout or remote history.
"""

import os
import re
import subprocess
import sys
import time

HOME = os.path.expanduser("~")
WORKTREE_ROOT = os.path.join(HOME, "agent-worktrees")
SLUG = re.compile(r"^[a-z0-9][a-z0-9-]{0,40}$")


def fail(message, code=1):
    print(f"BLOCKED: {message}", file=sys.stderr)
    raise SystemExit(code)


def git(args, cwd=None):
    return subprocess.run(
        ["git", *args], cwd=cwd, text=True, capture_output=True
    )


def toplevel(path):
    result = git(["rev-parse", "--show-toplevel"], cwd=path)
    if result.returncode != 0:
        fail(f"not a git repository: {path}")
    return result.stdout.strip()


def absolute(path):
    return os.path.realpath(os.path.expanduser(path))


def default_ref(repo):
    result = git(["symbolic-ref", "refs/remotes/origin/HEAD"], cwd=repo)
    if result.returncode == 0 and result.stdout.strip():
        ref = result.stdout.strip()
        for prefix in ("refs/remotes/", "refs/heads/"):
            if ref.startswith(prefix):
                return ref[len(prefix):]
        return ref
    for candidate in ("origin/main", "origin/master", "main", "master"):
        probe = git(["rev-parse", "--verify", "--quiet", candidate], cwd=repo)
        if probe.returncode == 0:
            return candidate
    return "HEAD"


def in_progress(repo):
    common = git(
        ["rev-parse", "--path-format=absolute", "--git-common-dir"], cwd=repo
    )
    if common.returncode != 0:
        fail("cannot locate the git directory")
    common_dir = common.stdout.strip()
    markers = {
        "MERGE_HEAD": "merge",
        "REBASE_HEAD": "rebase",
        "CHERRY_PICK_HEAD": "cherry-pick",
        "REVERT_HEAD": "revert",
        "BISECT_LOG": "bisect",
    }
    found = {name for file, name in markers.items() if os.path.exists(os.path.join(common_dir, file))}
    for directory, name in (("rebase-merge", "rebase"), ("rebase-apply", "rebase")):
        if os.path.isdir(os.path.join(common_dir, directory)):
            found.add(name)
    return sorted(found)


def dirty_count(repo):
    result = git(["status", "--porcelain"], cwd=repo)
    return len([line for line in result.stdout.splitlines() if line.strip()])


def current_branch(repo):
    result = git(["branch", "--show-current"], cwd=repo)
    return result.stdout.strip() or "(detached)"


def agent_worktrees(repo):
    result = git(["worktree", "list", "--porcelain"], cwd=repo)
    branches = []
    for line in result.stdout.splitlines():
        if line.startswith("branch refs/heads/agent/"):
            branches.append(line.removeprefix("branch refs/heads/"))
    return branches


def cmd_preflight(path):
    repo = toplevel(path)
    blocked = in_progress(repo)
    dirty = dirty_count(repo)
    print("PREFLIGHT: " + ("BLOCKED" if blocked else "OK"))
    print(f"REPO: {repo}")
    print(f"BRANCH: {current_branch(repo)}")
    print(f"DEFAULT: {default_ref(repo)}")
    print(f"DIRTY: {dirty} file(s) — the user checkout is never modified")
    print("IN_PROGRESS: " + (", ".join(blocked) if blocked else "none"))
    print("AGENT_WORKTREES: " + (", ".join(agent_worktrees(repo)) if agent_worktrees(repo) else "none"))
    if blocked:
        fail("the checkout has an unfinished " + "/".join(blocked) + "; finish or abort it first")


def cmd_create(repo_path, task):
    if not SLUG.match(task):
        fail("task must be a lowercase slug: letters, digits, hyphens (max 41 chars)")
    repo = toplevel(repo_path)
    blocked = in_progress(repo)
    if blocked:
        fail("refusing while the checkout has an unfinished " + "/".join(blocked))
    base = default_ref(repo)
    stamp = int(time.time())
    branch = f"agent/{task}-{stamp}"
    path = os.path.join(WORKTREE_ROOT, os.path.basename(repo), f"{task}-{stamp}")
    if os.path.exists(path):
        fail(f"worktree path already exists: {path}")
    result = git(["worktree", "add", "-b", branch, path, base], cwd=repo)
    if result.returncode != 0:
        fail((result.stderr or result.stdout).strip())
    print("CREATED")
    print(f"WORKTREE: {path}")
    print(f"BRANCH: {branch}")
    print(f"BASE: {base}")
    print("The user checkout was not modified.")


def cmd_status(path):
    root = toplevel(path)
    if root != absolute(path):
        fail(f"not a worktree root: {path}")
    base = default_ref(root)
    print(f"WORKTREE: {root}")
    print(f"BRANCH: {current_branch(root)}")
    print(f"BASE: {base}")
    print(f"DIRTY: {dirty_count(root)} file(s)")
    log = git(["log", "--oneline", f"{base}..HEAD"], cwd=root)
    commits = [line for line in log.stdout.splitlines() if line.strip()]
    print(f"COMMITS: {len(commits)} ahead of {base}")
    for line in commits[:20]:
        print(f"  {line}")
    diff = git(["diff", "--stat", f"{base}...HEAD"], cwd=root)
    if diff.stdout.strip():
        print("DIFFSTAT:")
        print(diff.stdout.rstrip())


def cmd_finish(path):
    root = toplevel(path)
    root = absolute(root)
    root_real = os.path.realpath(root)
    if not root_real.startswith(os.path.realpath(WORKTREE_ROOT) + os.sep):
        fail(f"refusing to remove a worktree outside {WORKTREE_ROOT}: {root}")
    branch = current_branch(root)
    if not branch.startswith("agent/"):
        fail(f"refusing to remove a worktree on branch {branch}; expected agent/*")
    if dirty_count(root) > 0:
        fail("worktree has uncommitted changes; review or commit them first")
    common = git(["rev-parse", "--path-format=absolute", "--git-common-dir"], cwd=root)
    common_dir = common.stdout.strip()
    main_repo = os.path.dirname(common_dir) if os.path.basename(common_dir) == ".git" else None
    result = git(["worktree", "remove", root], cwd=main_repo)
    if result.returncode != 0:
        fail((result.stderr or result.stdout).strip())
    print("REMOVED")
    print(f"WORKTREE: {root}")
    print(f"BRANCH KEPT: {branch} (delete it deliberately once merged or abandoned)")


def main(argv):
    if len(argv) < 2:
        fail("usage: repo_guard.py {preflight <repo>|create <repo> <task>|status <worktree>|finish <worktree>}")
    command, args = argv[1], argv[2:]
    if command == "preflight" and len(args) == 1:
        cmd_preflight(args[0])
    elif command == "create" and len(args) == 2:
        cmd_create(args[0], args[1])
    elif command == "status" and len(args) == 1:
        cmd_status(args[0])
    elif command == "finish" and len(args) == 1:
        cmd_finish(args[0])
    else:
        fail(f"unknown or incomplete command: {command}")


if __name__ == "__main__":
    main(sys.argv)
