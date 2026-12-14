//! Durable, searchable memory shared by all Vega sessions.
//!
//! Memory is deliberately small and explicit: decisions, paths, verified
//! results and handoffs, not a copy of the transcript. The store lives in the
//! user's data directory and is scoped by workspace; `global` is shared.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MemoryEntry {
    pub id: i64,
    pub scope: String,
    pub kind: String,
    pub text: String,
    pub tags: String,
    pub source: String,
    pub created_at: i64,
    pub pinned: bool,
}

pub const GLOBAL_SCOPE: &str = "global";
const MAX_TEXT: usize = 4_000;

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("memory.db")
}

fn open(data_dir: &Path) -> Result<Connection> {
    let path = path(data_dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let conn = Connection::open(&path).with_context(|| format!("opening {}", path.display()))?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA busy_timeout = 5000;
         CREATE TABLE IF NOT EXISTS memory (
             id INTEGER PRIMARY KEY,
             scope TEXT NOT NULL,
             kind TEXT NOT NULL,
             text TEXT NOT NULL,
             tags TEXT NOT NULL DEFAULT '',
             source TEXT NOT NULL DEFAULT '',
             created_at INTEGER NOT NULL,
             pinned INTEGER NOT NULL DEFAULT 0,
             UNIQUE(scope, text)
         );
         CREATE INDEX IF NOT EXISTS memory_scope_idx ON memory(scope, pinned, created_at);",
    )?;
    // FTS5 is optional at build time. The LIKE fallback below keeps memory
    // searchable even when the bundled SQLite lacks FTS5.
    let _ = conn.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS memory_fts USING fts5(text, tags, content='memory', content_rowid='id');
         CREATE TRIGGER IF NOT EXISTS memory_ai AFTER INSERT ON memory BEGIN
             INSERT INTO memory_fts(rowid, text, tags) VALUES (new.id, new.text, new.tags);
         END;
         CREATE TRIGGER IF NOT EXISTS memory_ad AFTER DELETE ON memory BEGIN
             INSERT INTO memory_fts(memory_fts, rowid, text, tags) VALUES ('delete', old.id, old.text, old.tags);
         END;
         CREATE TRIGGER IF NOT EXISTS memory_au AFTER UPDATE ON memory BEGIN
             INSERT INTO memory_fts(memory_fts, rowid, text, tags) VALUES ('delete', old.id, old.text, old.tags);
             INSERT INTO memory_fts(rowid, text, tags) VALUES (new.id, new.text, new.tags);
         END;",
    );
    Ok(conn)
}

fn has_fts(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type='table' AND name='memory_fts'",
        [],
        |_| Ok(()),
    )
    .optional()
    .ok()
    .flatten()
    .is_some()
}

fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<MemoryEntry> {
    Ok(MemoryEntry {
        id: row.get(0)?,
        scope: row.get(1)?,
        kind: row.get(2)?,
        text: row.get(3)?,
        tags: row.get(4)?,
        source: row.get(5)?,
        created_at: row.get(6)?,
        pinned: row.get::<_, i64>(7)? != 0,
    })
}

fn normalize_tags(tags: Option<&str>) -> String {
    tags.unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .collect::<Vec<_>>()
        .join(",")
}

pub fn remember(
    data_dir: &Path,
    scope: &str,
    kind: &str,
    text: &str,
    tags: Option<&str>,
    source: &str,
    pinned: bool,
) -> Result<MemoryEntry> {
    let text = text.trim();
    if text.is_empty() {
        bail!("memory text is empty");
    }
    if text.chars().count() > MAX_TEXT {
        bail!("memory text is longer than {MAX_TEXT} characters");
    }
    let tags = normalize_tags(tags);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    let conn = open(data_dir)?;
    conn.execute(
        "INSERT OR IGNORE INTO memory (scope, kind, text, tags, source, created_at, pinned)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![scope, kind, text, tags, source, now, pinned as i64],
    )?;
    conn.query_row(
        "SELECT id, scope, kind, text, tags, source, created_at, pinned
         FROM memory WHERE scope = ?1 AND text = ?2",
        params![scope, text],
        row,
    )
    .context("reading the remembered entry")
}

fn like_query(query: &str) -> String {
    let escaped = query
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

pub fn recall(data_dir: &Path, scope: &str, query: &str, limit: usize) -> Result<Vec<MemoryEntry>> {
    let conn = open(data_dir)?;
    let limit = limit.clamp(1, 50) as i64;
    let query = query.trim();
    if query.is_empty() {
        return recent(data_dir, scope, limit as usize);
    }
    if has_fts(&conn) {
        let terms = query
            .split_whitespace()
            .map(|term| format!("\"{}\"", term.replace('"', "")))
            .collect::<Vec<_>>()
            .join(" OR ");
        if !terms.is_empty() {
            let mut statement = conn.prepare(
                "SELECT m.id, m.scope, m.kind, m.text, m.tags, m.source, m.created_at, m.pinned
                 FROM memory_fts f JOIN memory m ON m.id = f.rowid
                 WHERE m.scope IN (?1, 'global') AND memory_fts MATCH ?2
                 ORDER BY m.pinned DESC, bm25(memory_fts), m.created_at DESC LIMIT ?3",
            )?;
            let rows = statement.query_map(params![scope, terms, limit], row)?;
            let entries: Vec<MemoryEntry> = rows.filter_map(Result::ok).collect();
            if !entries.is_empty() {
                return Ok(entries);
            }
        }
    }
    let pattern = like_query(query);
    let mut statement = conn.prepare(
        "SELECT id, scope, kind, text, tags, source, created_at, pinned
         FROM memory WHERE scope IN (?1, 'global')
           AND (text LIKE ?2 ESCAPE '\\' OR tags LIKE ?2 ESCAPE '\\')
         ORDER BY pinned DESC, created_at DESC LIMIT ?3",
    )?;
    let rows = statement.query_map(params![scope, pattern, limit], row)?;
    Ok(rows.filter_map(Result::ok).collect())
}

pub fn recent(data_dir: &Path, scope: &str, limit: usize) -> Result<Vec<MemoryEntry>> {
    let conn = open(data_dir)?;
    let mut statement = conn.prepare(
        "SELECT id, scope, kind, text, tags, source, created_at, pinned
         FROM memory WHERE scope IN (?1, 'global')
         ORDER BY pinned DESC, created_at DESC LIMIT ?2",
    )?;
    let rows = statement.query_map(params![scope, limit.clamp(1, 100) as i64], row)?;
    Ok(rows.filter_map(Result::ok).collect())
}

/// Import the small, human-maintained project memory files. Each import
/// replaces the previous entry for that file, so edits do not pile up.
pub fn import_project_files(data_dir: &Path, workspace: &Path) -> Result<usize> {
    let scope = workspace.to_string_lossy().to_string();
    let mut imported = 0usize;
    for relative in ["AGENTS.md", "MEMORY.md", "docs/HANDOFF.md"] {
        let path = workspace.join(relative);
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let source = format!("project:{relative}");
        let conn = open(data_dir)?;
        conn.execute(
            "DELETE FROM memory WHERE scope = ?1 AND source = ?2",
            params![scope, source],
        )?;
        let text: String = text.chars().take(MAX_TEXT).collect();
        let tags = if relative.ends_with("HANDOFF.md") {
            "project,handoff"
        } else {
            "project,rules"
        };
        remember(
            data_dir,
            &scope,
            "project",
            &text,
            Some(tags),
            &source,
            true,
        )?;
        imported += 1;
    }
    Ok(imported)
}

pub fn list(data_dir: &Path, scope: &str) -> Result<Vec<MemoryEntry>> {
    recent(data_dir, scope, 200)
}

pub fn forget(data_dir: &Path, id: i64) -> Result<bool> {
    let conn = open(data_dir)?;
    Ok(conn.execute("DELETE FROM memory WHERE id = ?1", params![id])? > 0)
}

pub fn set_pinned(data_dir: &Path, id: i64, pinned: bool) -> Result<bool> {
    let conn = open(data_dir)?;
    Ok(conn.execute(
        "UPDATE memory SET pinned = ?1 WHERE id = ?2",
        params![pinned as i64, id],
    )? > 0)
}

/// Return a deliberately bounded memory block for the system prompt:
/// pinned entries first, then the best matches for the current task.
pub fn context(data_dir: &Path, scope: &str, query: &str) -> Result<String> {
    let mut selected = recent(data_dir, scope, 8)?
        .into_iter()
        .filter(|entry| entry.pinned)
        .collect::<Vec<_>>();
    for entry in recall(data_dir, scope, query, 6)? {
        if selected.iter().any(|existing| existing.id == entry.id) {
            continue;
        }
        selected.push(entry);
        if selected.len() >= 10 {
            break;
        }
    }
    if selected.is_empty() {
        return Ok(String::new());
    }
    let mut out = String::from(
        "Durable memory (verified project facts and handoffs; use recall for more):\n",
    );
    for entry in selected {
        let text: String = entry.text.chars().take(400).collect();
        out.push_str(&format!(
            "- [{}] {}{}\n",
            entry.kind,
            text.replace('\n', " "),
            if entry.pinned { " (pinned)" } else { "" }
        ));
    }
    Ok(out.chars().take(400).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_recalls_deduplicates_and_forgets() {
        let data = tempfile::tempdir().unwrap();
        let first = remember(
            data.path(),
            "ws",
            "decision",
            "Use FTS5 for memory",
            Some("db,design"),
            "s1",
            true,
        )
        .unwrap();
        let again = remember(
            data.path(),
            "ws",
            "decision",
            "Use FTS5 for memory",
            Some("db"),
            "s2",
            false,
        )
        .unwrap();
        assert_eq!(first.id, again.id);
        assert!(first.pinned);
        let hits = recall(data.path(), "ws", "FTS5", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].text, "Use FTS5 for memory");
        assert!(context(data.path(), "ws", "FTS5")
            .unwrap()
            .contains("pinned"));
        assert!(forget(data.path(), first.id).unwrap());
        assert!(list(data.path(), "ws").unwrap().is_empty());
    }

    #[test]
    fn imports_and_replaces_project_files() {
        let data = tempfile::tempdir().unwrap();
        let workspace = tempfile::tempdir().unwrap();
        std::fs::write(workspace.path().join("AGENTS.md"), "Rule one").unwrap();
        assert_eq!(
            import_project_files(data.path(), workspace.path()).unwrap(),
            1
        );
        std::fs::write(workspace.path().join("AGENTS.md"), "Rule two").unwrap();
        assert_eq!(
            import_project_files(data.path(), workspace.path()).unwrap(),
            1
        );
        let entries = list(data.path(), &workspace.path().to_string_lossy()).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].text, "Rule two");
        assert!(entries[0].pinned);
    }
}
