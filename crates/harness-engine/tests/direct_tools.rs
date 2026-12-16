//! The direct-provider flag must replace the MCP transport without changing
//! the tool names the model sees.

use std::path::PathBuf;
use std::sync::Arc;

use harness_engine::mcp;
use harness_engine::tools::{ToolPolicy, ToolScopes, ToolSet};

#[tokio::test]
async fn direct_provider_skips_mcp_and_keeps_tool_names() {
    std::env::set_var("HARNESS_DIRECT_TOOLS", "web,orchestrator");
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("mcp.json");
    std::fs::write(
        &config,
        r#"{"servers":[{"name":"web","command":"/does/not/exist"},{"name":"orchestrator","command":"/does/not/exist"}]}"#,
    )
    .unwrap();

    // Both servers are skipped before their configured command is inspected.
    let loaded = mcp::load(&config).await.unwrap();
    assert!(loaded.servers.is_empty());

    // The direct definitions are advertised under the original MCP names.
    let tools = ToolSet::new(
        PathBuf::from("."),
        ToolPolicy::Full,
        Arc::new(Vec::new()),
        Arc::new(Vec::new()),
        ToolScopes::default(),
        false,
        false,
        false,
        false,
        false,
    );
    let names = tools.names();
    assert!(names.contains(&"mcp__web__render_validate".to_string()));
    assert!(names.contains(&"mcp__orchestrator__orchestrate".to_string()));
    let definitions = tools.definitions();
    assert!(definitions.iter().any(|definition| {
        definition
            .get("function")
            .and_then(|function| function.get("name"))
            .and_then(|name| name.as_str())
            == Some("mcp__web__render_validate")
    }));

    // Execute through ToolSet, using a fake renderer in a scratch HOME.
    let old_home = std::env::var_os("HOME");
    let home = tempfile::tempdir().unwrap();
    std::env::set_var("HOME", home.path());
    let bin = home.path().join(".local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let renderer = bin.join("sirius-render-validate");
    std::fs::write(
        &renderer,
        "#!/bin/sh\nprintf '%s\\n' '{\"ok\":true}'\n",
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&renderer).unwrap().permissions();
    use std::os::unix::fs::PermissionsExt;
    permissions.set_mode(0o755);
    std::fs::set_permissions(&renderer, permissions).unwrap();

    let output = tools
        .execute(
            "mcp__web__render_validate",
            r#"{"target":"/tmp/page.html"}"#,
        )
        .await
        .unwrap();
    assert!(output.contains("\"ok\":true"));

    match old_home {
        Some(value) => std::env::set_var("HOME", value),
        None => std::env::remove_var("HOME"),
    }
    std::env::remove_var("HARNESS_DIRECT_TOOLS");
}
