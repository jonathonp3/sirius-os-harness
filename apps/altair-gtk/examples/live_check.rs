use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use harness_engine::agent::{self, Config, EventSink};
use harness_engine::approval;
use harness_engine::governor::{Governor, ModelInfo};
use harness_engine::providers;
use harness_engine::registry;
use harness_engine::session::Session;
use harness_engine::tools::{ToolPolicy, ToolScopes};

fn secret(home: &std::path::Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(home.join(".config/altair/secrets.env")).ok()?;
    for line in text.lines() {
        let line = line.trim().strip_prefix("export ").unwrap_or(line.trim());
        let (key, value) = line.split_once('=')?;
        if key.trim() == name {
            let value = value.trim().trim_matches('"').trim_matches('\'');
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

struct Sink;
impl EventSink for Sink {
    fn session(&mut self, id: &str) {
        println!("SESSION {id}");
    }
    fn token(&mut self, text: &str) {
        print!("{text}");
        use std::io::Write;
        let _ = std::io::stdout().flush();
    }
    fn finish(&mut self) {
        println!();
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let home = PathBuf::from(std::env::var("HOME")?);
    let workspace = std::env::current_dir()?;
    let data = workspace.join(".live-check-data");
    let registry_path = home.join(".config/altair/models.json");
    let registry = registry::load(&registry_path)?.unwrap_or_else(|| {
        serde_json::from_str(include_str!("../../altair/config/models.json")).unwrap()
    });
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let names: Vec<String> = if wanted.is_empty() {
        vec!["deepseek-chat".into(), "kimi-k3".into()]
    } else {
        wanted
    };
    for name in names {
        let Some(profile) = registry.models.get(&name).cloned() else {
            eprintln!("missing profile {name}");
            continue;
        };
        let spec = profile
            .provider
            .as_deref()
            .and_then(providers::spec)
            .unwrap_or(providers::PROVIDERS[1]);
        let key_name = profile
            .api_key_env
            .as_deref()
            .or(spec.key_env)
            .unwrap_or("API key");
        let Some(key) = secret(&home, key_name) else {
            eprintln!("{name}: missing {key_name}");
            continue;
        };
        let max_tokens = profile.max_tokens.unwrap_or(64);
        let context = profile.context_limit.unwrap_or(spec.context_limit);
        let config = Config {
            endpoint: profile
                .endpoint
                .clone()
                .unwrap_or_else(|| spec.endpoint.to_string()),
            model: profile.model.clone(),
            api_key: Some(key),
            remote: true,
            workspace: workspace.clone(),
            data_dir: data.clone(),
            max_steps: 1,
            max_tokens,
            temperature: if spec.id == "kimi" { 1.0 } else { 0.0 },
            policy: ToolPolicy::ReadOnly,
            plugins: Arc::new(Vec::new()),
            mcp: Arc::new(Vec::new()),
            scopes: ToolScopes {
                allow: Vec::new(),
                deny: Vec::new(),
                rules: Vec::new(),
            },
            approver: approval::deny(),
            dry_run: false,
            think: false,
            reasoning_effort: None,
            disabled_skills: Vec::new(),
            disabled_plugins: Vec::new(),
            governor: Governor::new(
                ModelInfo {
                    model: profile.model.clone(),
                    n_ctx: context,
                    slots: 1,
                },
                context,
                max_tokens,
            ),
            cancel: Some(Arc::new(AtomicBool::new(false))),
            depth: 0,
            max_depth: 0,
            max_children: 0,
            mode: harness_engine::agent::AgentMode::Chat,
            web: false,
            allow_downloads: false,
            hide_tool_result_get: true,
            automation_mode: false,
        };
        let session = Session::create(&data, &config.model).await?;
        println!("== {name} ({}) ==", config.model);
        match agent::run(
            config,
            &session,
            "Reply with exactly: OK",
            Vec::new(),
            &mut Sink,
        )
        .await
        {
            Ok(outcome) => println!(
                "RESULT {} chars usage={:?}",
                outcome.content.chars().count(),
                outcome
                    .usage
                    .map(|u| (u.prompt_tokens, u.completion_tokens))
            ),
            Err(error) => println!("ERROR {error:#}"),
        }
    }
    Ok(())
}
