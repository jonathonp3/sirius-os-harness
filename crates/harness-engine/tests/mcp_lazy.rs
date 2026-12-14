//! Proves that an MCP server is discoverable without being spawned, and that
//! it starts on first tool call regardless of plugin state.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

/// `XDG_DATA_HOME` is process-wide, so tests that change it must not overlap.
static ENV_LOCK: Mutex<()> = Mutex::new(());

/// A minimal MCP server over stdio that records how often it was started.
const FAKE_SERVER: &str = r#"
import json, sys
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    method = msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{
            "protocolVersion":"2024-11-05","capabilities":{"tools":{}},
            "serverInfo":{"name":"fake","version":"1"}}}), flush=True)
    elif method == "notifications/initialized":
        pass
    elif method == "tools/list":
        print(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"tools":[
            {"name":"ping","description":"Ping the fake server",
             "inputSchema":{"type":"object","properties":{}}}]}}), flush=True)
    elif method == "tools/call":
        print(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{
            "content":[{"type":"text","text":"pong"}]}}), flush=True)
"#;

fn write_fixture(dir: &std::path::Path, marker: &std::path::Path) -> PathBuf {
    let script = dir.join("fake_mcp.py");
    std::fs::write(&script, FAKE_SERVER).unwrap();
    // Wrap the server so each process start is recorded.
    let wrapper = dir.join("start.sh");
    let mut f = std::fs::File::create(&wrapper).unwrap();
    writeln!(f, "#!/bin/sh").unwrap();
    writeln!(f, "echo start >> {}", marker.display()).unwrap();
    writeln!(f, "exec python3 {}", script.display()).unwrap();
    drop(f);
    std::process::Command::new("chmod")
        .args(["+x", wrapper.to_str().unwrap()])
        .status()
        .unwrap();

    let config = dir.join("mcp.json");
    let json = format!(
        r#"{{"servers":[{{"name":"fake","command":"{}"}}]}}"#,
        wrapper.display()
    );
    std::fs::write(&config, json).unwrap();
    config
}

fn starts(marker: &std::path::Path) -> usize {
    std::fs::read_to_string(marker)
        .map(|s| s.lines().count())
        .unwrap_or(0)
}

#[tokio::test]
async fn server_is_discoverable_without_spawning_and_starts_on_call() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("starts.log");
    let config = write_fixture(dir.path(), &marker);

    // Point the tool cache at a scratch dir so the test is hermetic.
    std::env::set_var("XDG_DATA_HOME", dir.path().join("data"));

    let first = harness_engine::mcp::load(&config).await.unwrap();
    assert_eq!(first.servers.len(), 1, "server must be discovered");
    assert_eq!(first.servers[0].tools.len(), 1, "tool schema must be known");
    assert_eq!(first.servers[0].tools[0].call_name, "mcp__fake__ping");

    // The cache was cold, so exactly one spawn was needed to learn the schemas.
    let after_first = starts(&marker);
    assert_eq!(after_first, 1, "cold cache spawns once");

    // Second load is warm: discovered, but nothing spawned.
    let second = harness_engine::mcp::load(&config).await.unwrap();
    assert_eq!(second.servers.len(), 1);
    assert_eq!(second.servers[0].tools.len(), 1);
    assert_eq!(starts(&marker), after_first, "warm cache must not spawn");

    // The configured transport is reported before the process is started.
    // Regression: this used to read "not started", which the settings panel
    // displayed as if the server were broken.
    assert_eq!(second.servers[0].transport_name(), "stdio");
    assert!(!second.servers[0].is_running(), "warm cache starts nothing");

    // Calling a tool starts the server on demand.
    let out = second.servers[0]
        .call_tool("ping", serde_json::json!({}))
        .await
        .unwrap();
    assert!(out.contains("pong"), "tool result: {out}");
    assert_eq!(starts(&marker), after_first + 1, "call spawns once");
    assert!(second.servers[0].is_running(), "running after the call");
    assert_eq!(
        second.servers[0].transport_name(),
        "stdio",
        "stable after start"
    );
}

#[tokio::test]
async fn plugin_state_does_not_gate_mcp() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("starts.log");
    let config = write_fixture(dir.path(), &marker);
    std::env::set_var("XDG_DATA_HOME", dir.path().join("data"));

    // Disable every plugin we can find, then confirm the server still loads.
    let _ = harness_engine::plugins::set_enabled("photocraft", false);
    let loaded = harness_engine::mcp::load(&config).await.unwrap();
    assert_eq!(loaded.servers.len(), 1, "MCP must ignore plugin enablement");
    assert_eq!(loaded.servers[0].tools.len(), 1);
}

#[test]
fn plugin_skills_are_recorded_by_installed_name() {
    // The prompt and the settings toggles match skills by the `name` in their
    // frontmatter, so the registry must not store manifest paths.
    let names = harness_engine::plugins::installed_skill_names(&[
        "skills/photocraft-design/SKILL.md".to_string(),
        "skills/markdown-formatter/SKILL.md".to_string(),
    ]);
    assert_eq!(names, vec!["photocraft-design", "markdown-formatter"]);
}

#[tokio::test]
async fn state_reports_idle_until_verified_then_running() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("starts.log");
    let config = write_fixture(dir.path(), &marker);
    std::env::set_var("XDG_DATA_HOME", dir.path().join("data"));

    // Warm the cache with one load so the next load spawns nothing.
    let _ = harness_engine::mcp::load(&config).await.unwrap();
    let loaded = harness_engine::mcp::load(&config).await.unwrap();
    let server = &loaded.servers[0];
    let before = starts(&marker);

    // Configured and callable, but nothing spawned: "idle" is healthy, not broken.
    assert_eq!(server.state(), "idle");
    assert!(!server.is_running());
    assert_eq!(starts(&marker), before, "reporting state must not spawn");

    // Verify is the explicit probe the settings panel uses. It starts the
    // server and re-lists tools.
    let tools = server.verify().await.unwrap();
    assert_eq!(tools, vec!["mcp__fake__ping".to_string()]);
    assert_eq!(server.state(), "running");
    assert!(server.is_running());
    assert_eq!(starts(&marker), before + 1, "verify spawns exactly once");

    // Verifying again reuses the live transport instead of respawning.
    let again = server.verify().await.unwrap();
    assert_eq!(again, vec!["mcp__fake__ping".to_string()]);
    assert_eq!(
        starts(&marker),
        before + 1,
        "second verify reuses the transport"
    );
}
