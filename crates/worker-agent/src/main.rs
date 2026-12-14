//! Sirius worker agent.
//!
//! Runs on each shared PC. It advertises capacity, grants short-lived leases,
//! and refuses new work while a local user or game is active. The Host must
//! hold a lease before dispatching a job.

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    env, fs,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    process::Command,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{net::UdpSocket, sync::RwLock};

#[derive(Clone, Deserialize)]
struct Config {
    #[serde(default = "default_worker_id")]
    worker_id: String,
    #[serde(default = "default_bind")]
    bind: String,
    #[serde(default = "default_discovery_port")]
    discovery_port: u16,
    #[serde(default = "default_query_port")]
    query_port: u16,
    #[serde(default)]
    classes: Vec<String>,
    #[serde(default)]
    model: String,
    #[serde(default = "default_model_endpoint")]
    model_endpoint: String,
    #[serde(default = "default_slots")]
    slots: u32,
    #[serde(default = "default_idle_seconds")]
    idle_seconds: u64,
    #[serde(default = "default_max_cpu")]
    max_cpu_percent: f32,
    #[serde(default = "default_max_gpu")]
    max_gpu_percent: u32,
    #[serde(default = "default_game_processes")]
    game_processes: Vec<String>,
    #[serde(default = "default_media_apps")]
    media_apps: Vec<String>,
    #[serde(default = "default_media_idle_seconds")]
    media_idle_seconds: u64,
    #[serde(default = "default_media_max_cpu")]
    media_max_cpu_percent: f32,
    #[serde(default = "default_media_max_gpu")]
    media_max_gpu_percent: u32,
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    model_service: Option<String>,
    #[serde(default)]
    stop_on_game: bool,
}

fn default_worker_id() -> String {
    "worker".into()
}
fn default_bind() -> String {
    "0.0.0.0:8765".into()
}
fn default_discovery_port() -> u16 {
    8766
}
fn default_query_port() -> u16 {
    8764
}
fn default_slots() -> u32 {
    1
}
fn default_model_endpoint() -> String {
    "http://127.0.0.1:8080".into()
}
fn default_idle_seconds() -> u64 {
    120
}
fn default_max_cpu() -> f32 {
    80.0
}
fn default_max_gpu() -> u32 {
    30
}
fn default_game_processes() -> Vec<String> {
    [
        "gamescope",
        "wine",
        "wine64",
        "proton",
        "cs2",
        "dota2",
        "eldenring",
        "cyberpunk2077",
        "heroic",
        "lutris",
        "mangohud",
        "vkbasalt",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}
fn default_media_apps() -> Vec<String> {
    [
        "firefox",
        "chrome",
        "chromium",
        "brave",
        "opera",
        "mpv",
        "vlc",
        "celluloid",
        "totem",
        "spotify",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}
fn default_media_idle_seconds() -> u64 {
    10
}
fn default_media_max_cpu() -> f32 {
    60.0
}
fn default_media_max_gpu() -> u32 {
    60
}

impl Config {
    fn bind_addr(&self) -> SocketAddr {
        self.bind
            .parse()
            .unwrap_or_else(|_| SocketAddr::from((Ipv4Addr::UNSPECIFIED, 8765)))
    }
    fn bind_port(&self) -> u16 {
        self.bind_addr().port()
    }
}

#[derive(Clone, Serialize, Default)]
struct Resources {
    cpu_percent: f32,
    cpu_count: u64,
    ram_total_mb: u64,
    ram_available_mb: u64,
    gpu_name: Option<String>,
    vram_total_mb: u64,
    vram_used_mb: u64,
    gpu_busy_percent: Option<u32>,
    user_idle_seconds: Option<u64>,
    user_active: bool,
    game_processes: Vec<String>,
    media_playing: bool,
    media_apps: Vec<String>,
}

#[derive(Clone, Serialize)]
struct Lease {
    id: String,
    class: String,
    created_at_ms: u128,
    expires_at_ms: u128,
    vram_gb: u64,
}

struct Inner {
    resources: Resources,
    leases: HashMap<String, Lease>,
    next_id: u64,
    preempted: bool,
}

struct AppState {
    config: Config,
    inner: RwLock<Inner>,
}

#[derive(Deserialize)]
struct LeaseRequest {
    class: String,
    #[serde(default)]
    vram_gb: Option<u64>,
    #[serde(default = "default_ttl")]
    ttl_seconds: u64,
}
fn default_ttl() -> u64 {
    60
}

#[derive(Serialize)]
struct Capacity {
    worker_id: String,
    agent_version: &'static str,
    model: String,
    model_endpoint: String,
    classes: Vec<String>,
    slots: u32,
    lease_count: usize,
    accepting: bool,
    hard_busy: bool,
    resource_busy: bool,
    resources: Resources,
    max_tokens_cap: u64,
    token_budget_aliases: Vec<&'static str>,
    timings: bool,
    not_implemented: Vec<&'static str>,
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

fn uptime_seconds() -> f64 {
    fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next().and_then(|v| v.parse().ok()))
        .unwrap_or(0.0)
}

fn cpu_count() -> u64 {
    fs::read_to_string("/sys/devices/system/cpu/online")
        .ok()
        .and_then(|s| {
            let s = s.trim();
            if let Some((a, b)) = s.split_once('-') {
                Some(b.parse::<u64>().ok()? - a.parse::<u64>().ok()? + 1)
            } else {
                s.parse::<u64>().ok()
            }
        })
        .unwrap_or_else(|| {
            fs::read_to_string("/proc/cpuinfo")
                .map(|s| s.matches("processor\t:").count() as u64)
                .unwrap_or(1)
                .max(1)
        })
}

fn cpu_percent() -> f32 {
    let load = fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|s| {
            s.split_whitespace()
                .next()
                .and_then(|v| v.parse::<f32>().ok())
        })
        .unwrap_or(0.0);
    let cpus = cpu_count().max(1) as f32;
    (load * 100.0 / cpus).min(100.0)
}

fn ram_mb() -> (u64, u64) {
    let mut total = 0;
    let mut available = 0;
    if let Ok(text) = fs::read_to_string("/proc/meminfo") {
        for line in text.lines() {
            if let Some(value) = line.strip_prefix("MemTotal:") {
                total = value
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0)
                    / 1024;
            }
            if let Some(value) = line.strip_prefix("MemAvailable:") {
                available = value
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0)
                    / 1024;
            }
        }
    }
    (total, available)
}

fn read_sysfs(path: &str) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Prefer the card with the largest VRAM. This avoids selecting the iGPU.
fn gpu_state() -> (Option<String>, u64, u64, Option<u32>) {
    let mut best: Option<(String, u64, u64, Option<u32>)> = None;
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("card") || name.contains('-') {
                continue;
            }
            let device = entry.path().join("device");
            let total =
                read_sysfs(&device.join("mem_info_vram_total").to_string_lossy()).unwrap_or(0);
            if total == 0 {
                continue;
            }
            let used =
                read_sysfs(&device.join("mem_info_vram_used").to_string_lossy()).unwrap_or(0);
            let busy =
                read_sysfs(&device.join("gpu_busy_percent").to_string_lossy()).map(|v| v as u32);
            let gpu_name = fs::read_to_string(device.join("product_name"))
                .ok()
                .map(|s| s.trim().to_string());
            let total_mb = total / 1024 / 1024;
            if best
                .as_ref()
                .map(|(_, t, _, _)| total_mb > *t)
                .unwrap_or(true)
            {
                best = Some((gpu_name.unwrap_or(name), total_mb, used / 1024 / 1024, busy));
            }
        }
    }
    best.map(|(n, t, u, b)| (Some(n), t, u, b))
        .unwrap_or((None, 0, 0, None))
}

fn session_id() -> Option<String> {
    if let Ok(id) = env::var("XDG_SESSION_ID") {
        if !id.is_empty() {
            return Some(id);
        }
    }
    let output = Command::new("loginctl")
        .args(["list-sessions", "--no-legend"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let user = env::var("USER").unwrap_or_default();
    let mut candidates = Vec::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() > 2 && fields[2] == user {
            candidates.push(fields[0].to_string());
        }
    }
    for id in &candidates {
        let output = Command::new("loginctl")
            .args(["show-session", id, "-p", "Type", "-p", "Remote"])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let mut session_type = String::new();
        let mut remote = String::new();
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("Type=") {
                session_type = v.trim().to_string();
            }
            if let Some(v) = line.strip_prefix("Remote=") {
                remote = v.trim().to_string();
            }
        }
        if remote == "no" && matches!(session_type.as_str(), "wayland" | "x11" | "mir") {
            return Some(id.clone());
        }
    }
    candidates.into_iter().next()
}

fn user_idle_seconds() -> Option<u64> {
    if let Some(seconds) = mutter_idle_seconds() {
        return Some(seconds);
    }
    if std::env::var("XDG_SESSION_TYPE")
        .map(|value| value != "wayland")
        .unwrap_or(true)
    {
        if let Ok(output) = Command::new("xprintidle").output() {
            if output.status.success() {
                let ms: u64 = String::from_utf8_lossy(&output.stdout)
                    .trim()
                    .parse()
                    .ok()?;
                return Some(ms / 1000);
            }
        }
    }
    let id = session_id()?;
    let output = Command::new("loginctl")
        .args([
            "show-session",
            &id,
            "-p",
            "IdleHint",
            "-p",
            "IdleSinceHintMonotonic",
        ])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut idle_hint = String::new();
    let mut since_us = 0u64;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("IdleHint=") {
            idle_hint = v.trim().to_string();
        }
        if let Some(v) = line.strip_prefix("IdleSinceHintMonotonic=") {
            since_us = v.trim().parse().unwrap_or(0);
        }
    }
    if idle_hint == "yes" && since_us > 0 {
        let idle = uptime_seconds() - (since_us as f64 / 1_000_000.0);
        Some(idle.max(0.0) as u64)
    } else {
        None
    }
}

fn mutter_idle_seconds() -> Option<u64> {
    let output = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.gnome.Mutter.IdleMonitor",
            "--object-path",
            "/org/gnome/Mutter/IdleMonitor/Core",
            "--method",
            "org.gnome.Mutter.IdleMonitor.GetIdletime",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let start = text.find("uint64 ")? + "uint64 ".len();
    let digits = text[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>();
    digits.parse::<u64>().ok().map(|ms| ms / 1000)
}

fn active_games(markers: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if let Ok(comm) = fs::read_to_string(entry.path().join("comm")) {
                let comm = comm.trim().to_string();
                let lower = comm.to_ascii_lowercase();
                for marker in markers {
                    if lower.contains(&marker.to_ascii_lowercase()) {
                        if !found.contains(&comm) {
                            found.push(comm.clone());
                        }
                        break;
                    }
                }
            }
        }
    }
    found.sort();
    found
}

fn active_media(markers: &[String]) -> (bool, Vec<String>) {
    let output = Command::new("pactl").args(["list", "sink-inputs"]).output();
    let Ok(output) = output else {
        return (false, Vec::new());
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut app = String::new();
    let mut corked = true;
    let mut found = Vec::new();
    let finish = |app: &str, corked: bool, found: &mut Vec<String>| {
        if !app.is_empty() && !corked {
            let lower = app.to_ascii_lowercase();
            if markers
                .iter()
                .any(|m| lower.contains(&m.to_ascii_lowercase()))
            {
                found.push(app.to_string());
            }
        }
    };
    for line in text.lines() {
        if line.trim_start().starts_with("Sink Input #") {
            finish(&app, corked, &mut found);
            app.clear();
            corked = true;
        } else if let Some(value) = line.trim().strip_prefix("application.name =") {
            app = value.trim().trim_matches('"').to_string();
        } else if line.trim() == "Corked: no" {
            corked = false;
        }
    }
    finish(&app, corked, &mut found);
    found.sort();
    found.dedup();
    (!found.is_empty(), found)
}

fn sample(config: &Config) -> Resources {
    let cpu_percent = cpu_percent();
    let (ram_total_mb, ram_available_mb) = ram_mb();
    let (gpu_name, vram_total_mb, vram_used_mb, gpu_busy_percent) = gpu_state();
    let user_idle_seconds = user_idle_seconds();
    let user_active = user_idle_seconds
        .map(|s| s < config.idle_seconds)
        .unwrap_or(false);
    let game_processes = active_games(&config.game_processes);
    let (media_playing, media_apps) = active_media(&config.media_apps);
    Resources {
        cpu_percent: (cpu_percent * 10.0).round() / 10.0,
        cpu_count: cpu_count(),
        ram_total_mb,
        ram_available_mb,
        gpu_name,
        vram_total_mb,
        vram_used_mb,
        gpu_busy_percent,
        user_idle_seconds,
        user_active,
        game_processes,
        media_playing,
        media_apps,
    }
}

fn passive_media(config: &Config, resources: &Resources) -> bool {
    resources.media_playing
        && resources.game_processes.is_empty()
        && resources
            .user_idle_seconds
            .map(|s| s >= config.media_idle_seconds)
            .unwrap_or(false)
}

fn hard_busy(config: &Config, resources: &Resources) -> bool {
    (resources.user_active && !passive_media(config, resources))
        || !resources.game_processes.is_empty()
}

fn resource_busy(config: &Config, resources: &Resources) -> bool {
    let passive = passive_media(config, resources);
    let cpu_limit = if passive {
        config.media_max_cpu_percent
    } else {
        config.max_cpu_percent
    };
    let gpu_limit = if passive {
        config.media_max_gpu_percent
    } else {
        config.max_gpu_percent
    };
    hard_busy(config, resources)
        || resources.cpu_percent > cpu_limit
        || resources
            .gpu_busy_percent
            .map(|v| v > gpu_limit)
            .unwrap_or(false)
}

fn capacity(config: &Config, inner: &Inner) -> Capacity {
    let leases = inner.leases.len();
    let hb = hard_busy(config, &inner.resources);
    let rb = resource_busy(config, &inner.resources);
    let slots = if passive_media(config, &inner.resources) {
        1
    } else {
        config.slots
    };
    Capacity {
        worker_id: config.worker_id.clone(),
        agent_version: env!("CARGO_PKG_VERSION"),
        model: config.model.clone(),
        model_endpoint: config.model_endpoint.clone(),
        classes: config.classes.clone(),
        slots,
        lease_count: leases,
        accepting: !rb && leases < slots as usize,
        hard_busy: hb,
        resource_busy: rb,
        resources: inner.resources.clone(),
        max_tokens_cap: 8192,
        token_budget_aliases: vec!["max_tokens", "max_completion_tokens", "max_output_tokens"],
        timings: true,
        not_implemented: vec!["response_format.json_schema", "constrained_decoding"],
    }
}

fn authorized(headers: &HeaderMap, token: &Option<String>) -> bool {
    match token {
        None => true,
        Some(expected) => headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .map(|v| v == format!("Bearer {expected}"))
            .unwrap_or(false),
    }
}

fn error(status: StatusCode, message: impl Into<String>) -> axum::response::Response {
    (
        status,
        Json(serde_json::json!({"ok": false, "error": message.into()})),
    )
        .into_response()
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({"status": "ok"}))
}

async fn get_capacity(State(state): State<Arc<AppState>>, headers: HeaderMap) -> impl IntoResponse {
    if !authorized(&headers, &state.config.token) {
        return error(StatusCode::UNAUTHORIZED, "unauthorized");
    }
    let inner = state.inner.read().await;
    Json(capacity(&state.config, &inner)).into_response()
}

async fn list_leases(State(state): State<Arc<AppState>>, headers: HeaderMap) -> impl IntoResponse {
    if !authorized(&headers, &state.config.token) {
        return error(StatusCode::UNAUTHORIZED, "unauthorized");
    }
    let inner = state.inner.read().await;
    let now = now_ms();
    let leases: Vec<Lease> = inner
        .leases
        .values()
        .filter(|l| l.expires_at_ms > now)
        .cloned()
        .collect();
    Json(serde_json::json!({"leases": leases})).into_response()
}

async fn create_lease(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(request): Json<LeaseRequest>,
) -> impl IntoResponse {
    if !authorized(&headers, &state.config.token) {
        return error(StatusCode::UNAUTHORIZED, "unauthorized");
    }
    if !state.config.classes.iter().any(|c| c == &request.class) {
        return error(
            StatusCode::BAD_REQUEST,
            format!(
                "class {} not served by {}",
                request.class, state.config.worker_id
            ),
        );
    }
    let mut inner = state.inner.write().await;
    let now = now_ms();
    inner.leases.retain(|_, lease| lease.expires_at_ms > now);
    let cap = capacity(&state.config, &inner);
    if !cap.accepting {
        return error(
            StatusCode::CONFLICT,
            if cap.hard_busy {
                "local user or game is active"
            } else {
                "worker is at its capacity limit"
            },
        );
    }
    let vram_gb = request.vram_gb.unwrap_or(0);
    let free_vram = inner
        .resources
        .vram_total_mb
        .saturating_sub(inner.resources.vram_used_mb)
        / 1024;
    if vram_gb > 0 && free_vram < vram_gb {
        return error(
            StatusCode::CONFLICT,
            format!("insufficient free VRAM: {free_vram} GB available, {vram_gb} GB requested"),
        );
    }
    inner.next_id += 1;
    let id = format!("{}-{}-{}", state.config.worker_id, now, inner.next_id);
    let ttl = request.ttl_seconds.clamp(5, 600);
    let lease = Lease {
        id: id.clone(),
        class: request.class.clone(),
        created_at_ms: now,
        expires_at_ms: now + (ttl as u128 * 1000),
        vram_gb,
    };
    inner.leases.insert(id.clone(), lease.clone());
    (
        StatusCode::CREATED,
        Json(serde_json::json!({"ok": true, "lease": lease})),
    )
        .into_response()
}

async fn renew_lease(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(request): Json<LeaseRequest>,
) -> impl IntoResponse {
    if !authorized(&headers, &state.config.token) {
        return error(StatusCode::UNAUTHORIZED, "unauthorized");
    }
    let mut inner = state.inner.write().await;
    let now = now_ms();
    let busy = hard_busy(&state.config, &inner.resources);
    let Some(lease) = inner.leases.get_mut(&id) else {
        return error(StatusCode::NOT_FOUND, "lease not found or expired");
    };
    if busy {
        return error(
            StatusCode::CONFLICT,
            "local user or game is active; lease not renewed",
        );
    }
    let ttl = request.ttl_seconds.clamp(5, 600);
    lease.expires_at_ms = now + (ttl as u128 * 1000);
    (
        StatusCode::OK,
        Json(serde_json::json!({"ok": true, "lease": lease})),
    )
        .into_response()
}

async fn release_lease(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> impl IntoResponse {
    if !authorized(&headers, &state.config.token) {
        return error(StatusCode::UNAUTHORIZED, "unauthorized");
    }
    let mut inner = state.inner.write().await;
    let removed = inner.leases.remove(&id).is_some();
    Json(serde_json::json!({"ok": true, "released": removed})).into_response()
}

async fn monitor(state: Arc<AppState>) {
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    loop {
        tick.tick().await;
        let resources = sample(&state.config);
        let mut inner = state.inner.write().await;
        let now = now_ms();
        inner.leases.retain(|_, lease| lease.expires_at_ms > now);
        inner.resources = resources;
        let game = !inner.resources.game_processes.is_empty();
        if state.config.stop_on_game && game && !inner.leases.is_empty() {
            inner.leases.clear();
            inner.preempted = true;
            let service = state.config.model_service.clone();
            drop(inner);
            if let Some(service) = service {
                let _ = Command::new("systemctl")
                    .args(["--user", "stop", &service])
                    .status();
                eprintln!("worker-agent: stopped {service} for local game");
            }
        } else if inner.preempted && !game && !inner.resources.user_active {
            inner.preempted = false;
            let service = state.config.model_service.clone();
            drop(inner);
            if let Some(service) = service {
                let _ = Command::new("systemctl")
                    .args(["--user", "start", &service])
                    .status();
                eprintln!("worker-agent: restarted {service} after local game");
            }
        }
    }
}

async fn announce(state: Arc<AppState>, port: u16) {
    let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await else {
        return;
    };
    if socket.set_broadcast(true).is_err() {
        eprintln!("worker-agent: cannot enable UDP broadcast");
    }
    let target = SocketAddr::from((Ipv4Addr::BROADCAST, port));
    let mut tick = tokio::time::interval(Duration::from_secs(5));
    loop {
        tick.tick().await;
        let payload = build_announcement(&state).await;
        let bytes = serde_json::to_vec(&payload).unwrap_or_default();
        let _ = socket.send_to(&bytes, target).await;
    }
}

async fn build_announcement(state: &Arc<AppState>) -> serde_json::Value {
    let inner = state.inner.read().await;
    let cap = capacity(&state.config, &inner);
    serde_json::json!({
        "type": "sirius-worker-announce",
        "worker_id": cap.worker_id,
        "endpoint": format!("http://{}:{}", local_ip(), state.config.bind_port()),
        "model_endpoint": cap.model_endpoint.clone(),
        "port": state.config.bind_port(),
        "classes": cap.classes,
        "model": cap.model,
        "slots": cap.slots,
        "accepting": cap.accepting,
        "hard_busy": cap.hard_busy,
        "resource_busy": cap.resource_busy,
        "leases": cap.lease_count,
        "gpu": cap.resources.gpu_name,
        "vram_total_mb": cap.resources.vram_total_mb,
        "vram_used_mb": cap.resources.vram_used_mb,
        "gpu_busy_percent": cap.resources.gpu_busy_percent,
        "user_idle_seconds": cap.resources.user_idle_seconds,
        "media_playing": cap.resources.media_playing,
        "media_apps": cap.resources.media_apps,
        "agent_version": cap.agent_version,
    })
}

async fn respond_to_queries(state: Arc<AppState>, port: u16) {
    let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).await else {
        return;
    };
    let mut buf = vec![0u8; 4096];
    loop {
        let Ok((len, peer)) = socket.recv_from(&mut buf).await else {
            continue;
        };
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&buf[..len]) else {
            continue;
        };
        if value.get("type").and_then(|v| v.as_str()) != Some("sirius-worker-query") {
            continue;
        }
        let payload = serde_json::to_vec(&build_announcement(&state).await).unwrap_or_default();
        let _ = socket.send_to(&payload, peer).await;
    }
}

fn local_ip() -> String {
    let output = Command::new("hostname").arg("-I").output();
    output
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .split_whitespace()
                .next()
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| "127.0.0.1".into())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let mut config_path = dirs_config();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => {
                if let Some(value) = args.next() {
                    config_path = PathBuf::from(value);
                }
            }
            "--help" | "-h" => {
                println!(
                    "sirius-worker-agent [--config PATH]\nDefault: {}",
                    config_path.display()
                );
                return Ok(());
            }
            other => return Err(format!("unknown argument: {other}").into()),
        }
    }
    let text = fs::read_to_string(&config_path)
        .map_err(|e| format!("cannot read {}: {e}", config_path.display()))?;
    let config: Config = serde_json::from_str(&text)?;
    let state = Arc::new(AppState {
        config: config.clone(),
        inner: RwLock::new(Inner {
            resources: sample(&config),
            leases: HashMap::new(),
            next_id: 0,
            preempted: false,
        }),
    });
    let udp_state = state.clone();
    let discovery_port = config.discovery_port;
    tokio::spawn(async move {
        announce(udp_state, discovery_port).await;
    });
    let query_state = state.clone();
    let query_port = config.query_port;
    tokio::spawn(async move {
        respond_to_queries(query_state, query_port).await;
    });
    tokio::spawn(monitor(state.clone()));
    let app = Router::new()
        .route("/health", get(health))
        .route("/v1/capacity", get(get_capacity))
        .route("/v1/leases", get(list_leases))
        .route("/v1/lease", post(create_lease))
        .route("/v1/lease/{id}/renew", post(renew_lease))
        .route("/v1/lease/{id}/release", post(release_lease))
        .with_state(state);
    let addr = config.bind_addr();
    let listener = tokio::net::TcpListener::bind(addr).await?;
    eprintln!(
        "sirius-worker-agent {} listening on {addr}",
        config.worker_id
    );
    axum::serve(listener, app).await?;
    Ok(())
}

fn dirs_config() -> PathBuf {
    let home = env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".config/sirius-worker-agent/config.json")
}
