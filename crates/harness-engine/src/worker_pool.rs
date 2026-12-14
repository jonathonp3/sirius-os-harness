use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct RemoteWorker {
    pub id: String,
    pub endpoint: String,
    pub model: String,
    pub agent_endpoint: String,
    pub api_key: Option<String>,
    pub agent_token: Option<String>,
    pub class: String,
    pub total_slots: usize,
}

#[derive(Debug, Deserialize)]
struct WorkerFile {
    workers: Vec<WorkerSpec>,
}

#[derive(Clone, Debug, Deserialize)]
struct WorkerSpec {
    id: String,
    endpoint: String,
    model: String,
    #[serde(default)]
    classes: Vec<String>,
    #[serde(default = "one")]
    slots: usize,
    #[serde(default)]
    agent_endpoint: Option<String>,
    #[serde(default)]
    api_key: Option<String>,
    #[serde(default)]
    agent_token: Option<String>,
}

fn one() -> usize {
    1
}

fn config_path() -> PathBuf {
    std::env::var_os("WORKER_POOL_CONFIG")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|home| PathBuf::from(home).join(".config/worker-pool/workers.json"))
        })
        .unwrap_or_else(|| PathBuf::from(".config/worker-pool/workers.json"))
}

fn client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .context("building worker client")
}

pub async fn select_worker(classes: &[&str]) -> Result<Option<RemoteWorker>> {
    let path = config_path();
    if !path.is_file() {
        return Ok(None);
    }
    let file: WorkerFile = serde_json::from_str(
        &std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?,
    )
    .with_context(|| format!("parsing {}", path.display()))?;
    let client = client()?;
    let mut best: Option<(RemoteWorker, f64)> = None;
    let mut total_slots = 0usize;
    for worker in file.workers {
        let Some(agent_endpoint) = worker.agent_endpoint.clone() else {
            continue;
        };
        let mut matched_class = None;
        for candidate in classes {
            if worker
                .classes
                .iter()
                .any(|served| served.as_str() == *candidate)
            {
                matched_class = Some((*candidate).to_string());
                break;
            }
        }
        let Some(class) = matched_class else {
            continue;
        };
        let mut request = client.get(format!(
            "{}/v1/capacity",
            agent_endpoint.trim_end_matches('/')
        ));
        if let Some(token) = worker.agent_token.as_deref() {
            request = request.bearer_auth(token);
        }
        let Ok(response) = request.send().await else {
            continue;
        };
        if !response.status().is_success() {
            continue;
        }
        let Ok(value) = response.json::<serde_json::Value>().await else {
            continue;
        };
        let accepting = value
            .get("accepting")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        if !accepting {
            continue;
        }
        let slots = value
            .get("slots")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(worker.slots as u64) as usize;
        let leases = value
            .get("lease_count")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize;
        total_slots = total_slots.saturating_add(slots.saturating_sub(leases));
        let ratio = leases as f64 / slots.max(1) as f64;
        let candidate = RemoteWorker {
            id: worker.id,
            endpoint: worker.endpoint.trim_end_matches('/').to_string(),
            model: worker.model,
            agent_endpoint: agent_endpoint.trim_end_matches('/').to_string(),
            api_key: worker.api_key,
            agent_token: worker.agent_token,
            class,
            total_slots,
        };
        if best
            .as_ref()
            .map(|(_, current)| ratio < *current)
            .unwrap_or(true)
        {
            best = Some((candidate, ratio));
        }
    }
    Ok(best.map(|(mut worker, _)| {
        worker.total_slots = total_slots;
        worker
    }))
}

impl RemoteWorker {
    pub async fn acquire(&self) -> Result<String> {
        let client = client()?;
        let mut request = client
            .post(format!("{}/v1/lease", self.agent_endpoint))
            .json(&serde_json::json!({"class": self.class, "ttl_seconds": 300}));
        if let Some(token) = self.agent_token.as_deref() {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.context("acquiring worker lease")?;
        if !response.status().is_success() {
            anyhow::bail!("worker lease rejected: {}", response.status());
        }
        let value: serde_json::Value = response.json().await.context("reading worker lease")?;
        value
            .get("lease")
            .and_then(|lease| lease.get("id"))
            .and_then(serde_json::Value::as_str)
            .map(ToString::to_string)
            .context("worker returned no lease id")
    }

    pub async fn release(&self, lease_id: &str) {
        let Ok(client) = client() else { return };
        let mut request = client
            .post(format!(
                "{}/v1/lease/{lease_id}/release",
                self.agent_endpoint
            ))
            .json(&serde_json::json!({}));
        if let Some(token) = self.agent_token.as_deref() {
            request = request.bearer_auth(token);
        }
        let _ = request.send().await;
    }
}
