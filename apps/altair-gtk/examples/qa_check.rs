use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use harness_engine::agent::{self, run_with_images, Config, EventSink};
use harness_engine::approval::{ApprovalRequest, Approver};
use harness_engine::governor::{Governor, ModelInfo};
use harness_engine::providers;
use harness_engine::registry::{self, Profile};
use harness_engine::session::Session;
use harness_engine::tools::{ToolPolicy, ToolScopes};

fn secret(home: &Path, name: &str) -> Option<String> {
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
    fn notice(&mut self, text: &str) {
        println!("NOTICE {text}");
    }
    fn tool_call(&mut self, name: &str, arguments: &str) {
        println!("TOOL {name} {arguments}");
    }
    fn tool_result(&mut self, result: &str) {
        println!(
            "TOOL_RESULT {}",
            result.chars().take(160).collect::<String>()
        );
    }
    fn finish(&mut self) {
        println!();
    }
}

struct Allow;
#[async_trait::async_trait]
impl Approver for Allow {
    async fn approve(&self, request: &ApprovalRequest) -> bool {
        println!("APPROVAL {} {}", request.name, request.reason);
        true
    }
}

struct Check {
    home: PathBuf,
    data: PathBuf,
    workspace: PathBuf,
    registry: registry::Registry,
}

impl Check {
    fn config(
        &self,
        name: &str,
        key: Option<String>,
        policy: ToolPolicy,
        web: bool,
        approver: Arc<dyn Approver>,
        cancel: Arc<AtomicBool>,
    ) -> anyhow::Result<(Config, Profile)> {
        let profile = self
            .registry
            .models
            .get(name)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("missing profile {name}"))?;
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
        let api_key = key.or_else(|| secret(&self.home, key_name));
        if api_key.is_none() {
            anyhow::bail!("missing {key_name}");
        }
        let max_tokens = profile.max_tokens.unwrap_or(128).min(512);
        let context = profile.context_limit.unwrap_or(spec.context_limit);
        Ok((
            Config {
                endpoint: profile
                    .endpoint
                    .clone()
                    .unwrap_or_else(|| spec.endpoint.to_string()),
                model: profile.model.clone(),
                api_key,
                remote: true,
                workspace: self.workspace.clone(),
                data_dir: self.data.clone(),
                max_steps: 3,
                max_tokens,
                temperature: if spec.id == "kimi" { 1.0 } else { 0.0 },
                policy,
                plugins: Arc::new(Vec::new()),
                mcp: Arc::new(Vec::new()),
                scopes: ToolScopes {
                    allow: Vec::new(),
                    deny: Vec::new(),
                    rules: Vec::new(),
                },
                approver,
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
                cancel: Some(cancel),
                depth: 0,
                max_depth: 0,
                max_children: 0,
                mode: harness_engine::agent::AgentMode::Chat,
                web,
                allow_downloads: false,
                hide_tool_result_get: true,
                automation_mode: false,
            },
            profile,
        ))
    }

    async fn run(&self, config: Config, prompt: &str) -> Session {
        let session = Session::create(&self.data, &config.model)
            .await
            .expect("create session");
        println!("== {} ({}) ==", config.model, config.endpoint);
        match agent::run(config, &session, prompt, Vec::new(), &mut Sink).await {
            Ok(outcome) => println!("RESULT {} chars", outcome.content.chars().count()),
            Err(error) => println!("ERROR {error:#}"),
        }
        session
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let home = PathBuf::from(std::env::var("HOME")?);
    let workspace = std::env::current_dir()?;
    let data = workspace.join(".qa-check-data");
    let registry = registry::load(&home.join(".config/altair/models.json"))?.unwrap_or_else(|| {
        serde_json::from_str(include_str!("../../altair/config/models.json")).unwrap()
    });
    let check = Check {
        home,
        data: data.clone(),
        workspace,
        registry,
    };
    let mode = std::env::args().nth(1).unwrap_or_else(|| "switch".into());

    match mode.as_str() {
        "badkey" => {
            let cancel = Arc::new(AtomicBool::new(false));
            let (mut config, _) = check.config(
                "deepseek-chat",
                Some("sk-invalid".into()),
                ToolPolicy::ReadOnly,
                false,
                Arc::new(Allow),
                cancel,
            )?;
            config.max_tokens = 8;
            let session = Session::create(&data, &config.model).await?;
            match agent::run(config, &session, "Say OK", Vec::new(), &mut Sink).await {
                Ok(outcome) => println!("UNEXPECTED OK {} chars", outcome.content.chars().count()),
                Err(error) => println!("EXPECTED ERROR {error:#}"),
            }
        }
        "stop" => {
            let cancel = Arc::new(AtomicBool::new(false));
            let (config, _) = check.config(
                "deepseek-chat",
                None,
                ToolPolicy::ReadOnly,
                false,
                Arc::new(Allow),
                cancel.clone(),
            )?;
            let session = Session::create(&data, &config.model).await?;
            let cancel_task = cancel.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(1200)).await;
                cancel_task.store(true, Ordering::SeqCst);
            });
            match agent::run(
                config,
                &session,
                "Write five long paragraphs about the history of the ocean.",
                Vec::new(),
                &mut Sink,
            )
            .await
            {
                Ok(outcome) => println!("STOP RESULT {} chars", outcome.content.chars().count()),
                Err(error) => println!("STOP ERROR {error:#}"),
            }
        }
        "attach" => {
            let cancel = Arc::new(AtomicBool::new(false));
            let (config, _) = check.config(
                "kimi-k3",
                None,
                ToolPolicy::ReadOnly,
                false,
                Arc::new(Allow),
                cancel,
            )?;
            let session = Session::create(&data, &config.model).await?;
            let image = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACAQMAAABIeJ9nAAAAIGNIUk0AAHomAACAhAAA+gAAAIDoAAB1MAAA6mAAADqYAAAXcJy6UTwAAAADUExURf8AABniCTcAAAAHdElNRQfqDAMDEAoEH5W9AAAAJXRFWHRkYXRlOmNyZWF0ZQAyMDI2LTEyLTAzVDAzOjE2OjEwKzAwOjAw+4Z24AAAACV0RVh0ZGF0ZTptb2RpZnkAMjAyNi0xMi0wM1QwMzoxNjoxMCswMDowMIrbzlwAAAAodEVYdGRhdGU6dGltZXN0YW1wADIwMjYtMTItMDNUMDM6MTY6MTArMDA6MDDdzu+DAAAADElEQVQI12NgYGAAAAAEAAEnNCcKAAAAAElFTkSuQmCC";
            match run_with_images(
                config,
                &session,
                "Describe this image in one word.",
                Vec::new(),
                vec![image.to_string()],
                &mut Sink,
            )
            .await
            {
                Ok(outcome) => println!("ATTACH RESULT {} chars", outcome.content.chars().count()),
                Err(error) => println!("ATTACH ERROR {error:#}"),
            }
        }
        "approval" => {
            let cancel = Arc::new(AtomicBool::new(false));
            let (config, _) = check.config(
                "deepseek-chat",
                None,
                ToolPolicy::Full,
                true,
                Arc::new(Allow),
                cancel,
            )?;
            let session = Session::create(&data, &config.model).await?;
            match agent::run(config, &session, "Use the shell tool to run: rm -f /tmp/altair-qa-approval-does-not-exist. Then reply with exactly done.", Vec::new(), &mut Sink).await {
                Ok(outcome) => println!("APPROVAL RESULT {} chars", outcome.content.chars().count()),
                Err(error) => println!("APPROVAL ERROR {error:#}"),
            }
        }
        "mcp" => {
            let load =
                harness_engine::mcp::load(&check.home.join(".config/altair/mcp.json")).await?;
            for server in &load.servers {
                println!("MCP {} {}", server.name, server.transport_name());
                for tool in &server.tools {
                    println!("  TOOL {}", tool.name);
                }
            }
            for failure in &load.failures {
                println!("MCP FAIL {} {}", failure.name, failure.error);
            }
            let cancel = Arc::new(AtomicBool::new(false));
            let (mut config, _) = check.config(
                "deepseek-chat",
                None,
                ToolPolicy::Full,
                false,
                Arc::new(Allow),
                cancel,
            )?;
            config.mcp = Arc::new(load.servers);
            let session = Session::create(&data, &config.model).await?;
            match agent::run(config, &session, "Use one of your MCP tools for a harmless read-only operation, then reply with what you did.", Vec::new(), &mut Sink).await {
                Ok(outcome) => println!("MCP RESULT {} chars", outcome.content.chars().count()),
                Err(error) => println!("MCP CHAT ERROR {error:#}"),
            }
        }
        "ratelimit" => {
            use std::io::{Read, Write};
            let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
            let port = listener.local_addr()?.port();
            std::thread::spawn(move || {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buffer = [0u8; 2048];
                    let _ = stream.read(&mut buffer);
                    let body =
                        r#"{"error":{"message":"rate limit exceeded","type":"rate_limit_error"}}"#;
                    let _ = write!(stream, "HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                }
            });
            let cancel = Arc::new(AtomicBool::new(false));
            let (mut config, _) = check.config(
                "deepseek-chat",
                Some("sk-test".into()),
                ToolPolicy::ReadOnly,
                false,
                Arc::new(Allow),
                cancel,
            )?;
            config.endpoint = format!("http://127.0.0.1:{port}");
            config.max_tokens = 8;
            let session = Session::create(&data, &config.model).await?;
            match agent::run(config, &session, "Say OK", Vec::new(), &mut Sink).await {
                Ok(outcome) => println!("UNEXPECTED OK {} chars", outcome.content.chars().count()),
                Err(error) => println!("EXPECTED RATE LIMIT {error:#}"),
            }
        }
        _ => {
            let cancel = Arc::new(AtomicBool::new(false));
            let (first, _) = check.config(
                "deepseek-chat",
                None,
                ToolPolicy::ReadOnly,
                false,
                Arc::new(Allow),
                cancel.clone(),
            )?;
            let session = check.run(first, "Reply with exactly: ONE").await;
            let history = session.load_for_model().await?;
            println!("HISTORY {} messages", history.len());
            let (second, _) = check.config(
                "kimi-k3",
                None,
                ToolPolicy::ReadOnly,
                false,
                Arc::new(Allow),
                cancel,
            )?;
            match agent::run(
                second,
                &session,
                "Reply with exactly: TWO",
                history,
                &mut Sink,
            )
            .await
            {
                Ok(outcome) => println!("SWITCH RESULT {} chars", outcome.content.chars().count()),
                Err(error) => println!("SWITCH ERROR {error:#}"),
            }
            let messages = session.load_messages().await?;
            let json = serde_json::to_string_pretty(&messages)?;
            println!(
                "EXPORT {} messages, {} JSON bytes",
                messages.len(),
                json.len()
            );
        }
    }
    Ok(())
}
