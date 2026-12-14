//! Hardware/model probing and prompt-budget enforcement.

use std::fs;

use anyhow::{Context, Result};
use serde_json::Value;

use crate::llm::Message;

const SAFETY_TOKENS: usize = 4_096;

#[derive(Debug, Clone, Default)]
pub struct Hardware {
    pub cpus: usize,
    pub ram_total_mb: u64,
    pub ram_available_mb: u64,
    pub vram_total_mb: Option<u64>,
    pub vram_used_mb: Option<u64>,
}

impl Hardware {
    pub fn probe() -> Self {
        let (ram_total_mb, ram_available_mb) = read_meminfo();
        let (vram_total_mb, vram_used_mb) = read_vram();
        Self {
            cpus: std::thread::available_parallelism()
                .map(|value| value.get())
                .unwrap_or(0),
            ram_total_mb,
            ram_available_mb,
            vram_total_mb,
            vram_used_mb,
        }
    }
}

fn read_meminfo() -> (u64, u64) {
    let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let mut total = 0;
    let mut available = 0;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total = kb(rest);
        }
        if let Some(rest) = line.strip_prefix("MemAvailable:") {
            available = kb(rest);
        }
    }
    (total, available)
}

fn kb(value: &str) -> u64 {
    value
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse::<u64>()
        .unwrap_or(0)
        / 1024
}

fn read_vram() -> (Option<u64>, Option<u64>) {
    let mut best: Option<(u64, u64)> = None;
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let is_card = name
                .strip_prefix("card")
                .map(|rest| {
                    !rest.is_empty() && rest.chars().all(|character| character.is_ascii_digit())
                })
                .unwrap_or(false);
            if !is_card {
                continue;
            }
            let device = entry.path().join("device");
            let total = fs::read_to_string(device.join("mem_info_vram_total"))
                .ok()
                .and_then(|value| value.trim().parse::<u64>().ok());
            if let Some(total) = total {
                let used = fs::read_to_string(device.join("mem_info_vram_used"))
                    .ok()
                    .and_then(|value| value.trim().parse::<u64>().ok())
                    .unwrap_or(0);
                if best
                    .map(|(best_total, _)| total > best_total)
                    .unwrap_or(true)
                {
                    best = Some((total, used));
                }
            }
        }
    }
    match best {
        Some((total, used)) => (Some(total / (1024 * 1024)), Some(used / (1024 * 1024))),
        None => (None, None),
    }
}

#[derive(Debug, Clone)]
pub struct ModelInfo {
    pub model: String,
    pub n_ctx: usize,
    pub slots: usize,
}

impl Default for ModelInfo {
    fn default() -> Self {
        Self {
            model: String::new(),
            n_ctx: 32_768,
            slots: 1,
        }
    }
}

pub async fn probe_model(endpoint: &str, model: &str) -> Result<ModelInfo> {
    let url = format!("{}/props", endpoint.trim_end_matches('/'));
    let value: Value = reqwest::get(&url)
        .await
        .with_context(|| format!("GET {url}"))?
        .error_for_status()
        .with_context(|| format!("{url} returned an error"))?
        .json()
        .await
        .context("parsing /props")?;
    let n_ctx = value
        .get("default_generation_settings")
        .and_then(|settings| settings.get("n_ctx"))
        .and_then(Value::as_u64)
        .or_else(|| value.get("n_ctx").and_then(Value::as_u64))
        .map(|value| value as usize)
        .unwrap_or(32_768);
    let slots = value
        .get("total_slots")
        .and_then(Value::as_u64)
        .map(|value| value as usize)
        .unwrap_or(1);
    let alias = value
        .get("model_alias")
        .and_then(Value::as_str)
        .unwrap_or(model)
        .to_string();
    Ok(ModelInfo {
        model: alias,
        n_ctx,
        slots,
    })
}

#[derive(Debug, Clone)]
pub struct Governor {
    pub model: String,
    pub model_ctx: usize,
    pub slots: usize,
    pub context_limit: usize,
    pub max_tokens: usize,
}

#[derive(Debug, Default)]
pub struct FitReport {
    pub dropped_turns: usize,
    pub truncated_tools: usize,
    pub truncated_user: bool,
    pub truncated_system: bool,
    pub estimate: usize,
    pub budget: usize,
}

impl FitReport {
    pub fn changed(&self) -> bool {
        self.dropped_turns > 0
            || self.truncated_tools > 0
            || self.truncated_user
            || self.truncated_system
    }

    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.dropped_turns > 0 {
            parts.push(format!("dropped {} old turn(s)", self.dropped_turns));
        }
        if self.truncated_tools > 0 {
            parts.push(format!("truncated {} tool result(s)", self.truncated_tools));
        }
        if self.truncated_user {
            parts.push("shortened the current input to fit".to_string());
        }
        if self.truncated_system {
            parts.push("shortened system instructions to fit".to_string());
        }
        parts.push(format!(
            "~{} / {} prompt tokens",
            self.estimate, self.budget
        ));
        parts.join(", ")
    }
}

impl Governor {
    pub fn new(info: ModelInfo, context_limit: usize, max_tokens: u32) -> Self {
        Self {
            model: info.model,
            model_ctx: info.n_ctx,
            slots: info.slots,
            context_limit: context_limit.max(512),
            max_tokens: max_tokens as usize,
        }
    }

    /// Automatic completion reservation derived from the server-reported
    /// window. About one eighth of the slot, bounded so tiny windows still get
    /// usable output and large windows do not hand the whole budget away.
    pub fn auto_max_tokens(&self) -> usize {
        let window = self.context_limit.min(self.model_ctx);
        (window / 8)
            .clamp(256, 2_048)
            .min(window.saturating_sub(256).max(256))
    }

    pub fn prompt_budget(&self) -> usize {
        let window = self.context_limit.min(self.model_ctx);
        // Scale the reserve with the actual window. A 16k model should not lose
        // the same 4k safety margin as a 128k model.
        let safety = (window / 16).clamp(512, SAFETY_TOKENS);
        window.saturating_sub(self.max_tokens + safety).max(256)
    }

    pub fn estimate(&self, messages: &[Message], tools: &[Value]) -> usize {
        let message_chars: usize = messages
            .iter()
            .map(|message| {
                let content = message.content.as_deref().map(str::len).unwrap_or(0);
                let calls: usize = message
                    .tool_calls
                    .as_ref()
                    .map(|calls| {
                        calls
                            .iter()
                            .map(|call| call.function.name.len() + call.function.arguments.len())
                            .sum()
                    })
                    .unwrap_or(0);
                content + calls + 16
            })
            .sum();
        let tool_chars: usize = tools.iter().map(|tool| tool.to_string().len()).sum();
        // Chars-per-token for this corpus, measured against the local
        // llama-server tokenizer: ~3.2 overall, but tool output tokenizes denser
        // (~3.0) than prose (~4.2), so the old divisor of 2 overstated the
        // prompt by 1.6x and refused sessions that fit with 390k to spare.
        // Dividing by 3 lands at ~1.08x - still conservative, but no longer
        // rejecting work the server would have accepted. An underestimate is
        // recovered by the "exceeds the available context size" retry path.
        (message_chars + tool_chars) / 3 + 32
    }

    /// Keep the prompt inside the budget, in escalating order: cap oversized
    /// tool results, drop the oldest complete turns, cap tool results harder,
    /// then shorten the current input and finally the system prompt. Never
    /// breaks a tool_call/tool_result pair.
    pub fn fit(&self, messages: &mut Vec<Message>, tools: &[Value]) -> FitReport {
        self.fit_stage(messages, tools, true)
    }

    /// As [`Governor::fit`], but `final_trim` gates the only two stages that
    /// destroy content the user cannot get back: shortening the current input
    /// and the system prompt.
    ///
    /// A caller that can ask the server for an exact token count runs with
    /// `false` first. The estimator divides by a flat 3 chars/token and is wrong
    /// in both directions - measured against the local tokenizer, Rust source is
    /// 4.11 chars/token (a 1.37x overestimate) while dense log output is 2.25
    /// (0.75x, an underestimate) - so an estimate a few percent over budget says
    /// nothing about whether the prompt fits. Trimming on that basis rewrites the
    /// prompt prefix as well, and prompt caching only pays off while that prefix
    /// stays byte-identical between turns.
    pub fn fit_stage(
        &self,
        messages: &mut Vec<Message>,
        tools: &[Value],
        final_trim: bool,
    ) -> FitReport {
        let budget = self.prompt_budget();
        let mut report = FitReport {
            budget,
            ..FitReport::default()
        };

        // A single tool result can be larger than the whole useful context.
        // Keep the full result in the UI/session, but always cap what is sent
        // back to the model, even when the history is otherwise small. Keep the
        // start and end: build/compiler errors live at the end of log output,
        // and the invocation that produced them at the start.
        for message in messages.iter_mut().filter(|message| message.role == "tool") {
            if let Some(content) = &message.content {
                if content.chars().count() > TOOL_RESULT_CHARS {
                    message.content = Some(truncate_tool_result(content, TOOL_RESULT_CHARS));
                    report.truncated_tools += 1;
                }
            }
        }

        // Drop the oldest complete turns until the prompt fits. A resumed
        // history is always [system, user, ...], so the first user message sits
        // at index 1 and can never be dropped on its own - the old version
        // stopped there and dropped nothing, every time, in every app. The
        // boundary is the *second* user message: draining [1..index) removes the
        // whole first turn and leaves a complete one behind, never an orphaned
        // tool_result.
        loop {
            let estimate = self.estimate(messages, tools);
            if estimate <= budget {
                break;
            }
            let boundary = messages
                .iter()
                .enumerate()
                .filter(|(_, message)| message.role == "user")
                .map(|(index, _)| index)
                .nth(1);
            let Some(index) = boundary else { break };
            if index <= 1 {
                break;
            }
            messages.drain(1..index);
            report.dropped_turns += 1;
        }

        if self.estimate(messages, tools) > budget {
            for message in messages.iter_mut().filter(|message| message.role == "tool") {
                if let Some(content) = &message.content {
                    if content.chars().count() > 800 {
                        message.content = Some(truncate_chars(content, 800));
                        report.truncated_tools += 1;
                    }
                }
            }
        }

        // Last resort: the remaining prompt may be one oversized current user
        // message. Keep its beginning and end, preserve the full text in the
        // session, and make the truncation visible through FitReport.
        if final_trim && self.estimate(messages, tools) > budget {
            if let Some(index) = messages.iter().rposition(|message| message.role == "user") {
                if let Some(content) = messages[index].content.clone() {
                    let over = self.estimate(messages, tools).saturating_sub(budget);
                    let chars: Vec<char> = content.chars().collect();
                    if chars.len() > 800 {
                        let remove = over
                            .saturating_mul(2)
                            .saturating_add(256)
                            .min(chars.len().saturating_sub(400));
                        let keep = chars.len().saturating_sub(remove).max(400);
                        let head_len = keep / 2;
                        let tail_len = keep - head_len;
                        let head: String = chars.iter().take(head_len).collect();
                        let tail: String = chars
                            .iter()
                            .skip(chars.len().saturating_sub(tail_len))
                            .collect();
                        messages[index].content = Some(format!(
                            "{head}\n\n...[current input shortened to fit the context; full text remains in this session]...\n\n{tail}"
                        ));
                        report.truncated_user = true;
                    }
                }
            }
        }

        // Final fallback: optional system detail (profile/skill/MCP inventory)
        // can be trimmed when the core rules and current request still fit.
        let system_over = self.estimate(messages, tools).saturating_sub(budget);
        if final_trim && system_over > 0 {
            if let Some(system) = messages
                .first_mut()
                .filter(|message| message.role == "system")
            {
                if let Some(content) = system.content.clone() {
                    let over = system_over;
                    let chars: Vec<char> = content.chars().collect();
                    if chars.len() > 1_200 {
                        let remove = over
                            .saturating_mul(2)
                            .saturating_add(256)
                            .min(chars.len().saturating_sub(1_200));
                        let keep = chars.len().saturating_sub(remove).max(1_200);
                        let head_len = keep * 3 / 4;
                        let tail_len = keep - head_len;
                        let head: String = chars.iter().take(head_len).collect();
                        let tail: String = chars
                            .iter()
                            .skip(chars.len().saturating_sub(tail_len))
                            .collect();
                        system.content = Some(format!(
                            "{head}\n\n...[system instructions shortened to fit the context; core rules remain]...\n\n{tail}"
                        ));
                        report.truncated_system = true;
                    }
                }
            }
        }

        report.estimate = self.estimate(messages, tools);
        report
    }
}

fn truncate_chars(text: &str, limit: usize) -> String {
    let mut out: String = text.chars().take(limit).collect();
    out.push_str("\n...[trimmed to fit the local context budget]");
    out
}

/// Cap for one tool result sent back to the model.
const TOOL_RESULT_CHARS: usize = 8_192;

fn truncate_tool_result(text: &str, limit: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= limit {
        return text.to_string();
    }
    let head_len = limit * 3 / 5;
    let tail_len = limit - head_len;
    let head: String = chars.iter().take(head_len).collect();
    let tail: String = chars.iter().skip(chars.len() - tail_len).collect();
    format!(
        "{head}\n...[middle of tool output omitted; full output remains in the session]...\n{tail}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_oversized_tool_results() {
        let mut messages = vec![
            Message::system("system"),
            Message::user("user"),
            Message::tool("t1".to_string(), "x".repeat(20_000)),
        ];
        let governor = Governor::new(
            ModelInfo {
                model: "test".to_string(),
                n_ctx: 4096,
                slots: 1,
            },
            4096,
            256,
        );
        let report = governor.fit(&mut messages, &[]);
        assert!(report.truncated_tools >= 1);
        let capped = messages[2].content.as_ref().unwrap();
        assert!(capped.chars().count() < 20_000);
        assert!(capped.contains("middle of tool output omitted"));
        // The tail survives, where compiler/build errors usually are.
        assert!(capped.ends_with('x'));
    }

    /// A resumed history is [system, user, ...]. The old drop loop bailed at
    /// index 1 and removed nothing, so an over-budget resume always failed.
    #[test]
    fn drops_oldest_turns_when_over_budget() {
        let big = "x".repeat(4_000);
        let mut messages = vec![Message::system("system")];
        for turn in 0..12 {
            messages.push(Message::user(format!("turn {turn} {big}")));
            messages.push(Message::assistant("ok".into(), Vec::new()));
        }
        let governor = Governor::new(
            ModelInfo {
                model: "test".to_string(),
                n_ctx: 8_192,
                slots: 1,
            },
            8_192,
            256,
        );
        let report = governor.fit(&mut messages, &[]);
        assert!(report.dropped_turns > 0, "expected old turns to be dropped");
        assert!(
            report.estimate <= report.budget,
            "estimate {} budget {}",
            report.estimate,
            report.budget
        );
        // The surviving history must still be well formed: system, then a user
        // message, and no tool result left without its call.
        assert_eq!(messages[0].role, "system");
        assert_eq!(messages[1].role, "user");
        assert!(messages.iter().all(|message| message.role != "tool"));
        // It stops as soon as the prompt fits, so several turns survive.
        let turns = messages
            .iter()
            .filter(|message| message.role == "user")
            .count();
        assert!(
            turns >= 1 && turns < 12,
            "expected a partial history, got {turns} turns"
        );
    }

    /// The estimator must not reject a prompt the server would accept. The old
    /// divisor of 2 overstated this corpus by 1.6x.
    #[test]
    fn estimate_tracks_real_token_density() {
        let governor = Governor::new(
            ModelInfo {
                model: "test".to_string(),
                n_ctx: 32_768,
                slots: 1,
            },
            32_768,
            256,
        );
        // Measured chars/token for this corpus is ~3.2; 3_000 chars of mixed
        // text must land near 1_000 tokens, not 1_500.
        let messages = vec![
            Message::system("system"),
            Message::user("abcdefghij".repeat(300)),
        ];
        let estimate = governor.estimate(&messages, &[]);
        assert!(
            estimate < 1_200,
            "estimate {estimate} too high for 3_000 chars"
        );
        assert!(
            estimate > 900,
            "estimate {estimate} too low for 3_000 chars"
        );
    }

    #[test]
    fn auto_token_reserve_tracks_the_server_window() {
        let mut small = Governor::new(
            ModelInfo {
                model: "test".to_string(),
                n_ctx: 12_288,
                slots: 2,
            },
            12_288,
            0,
        );
        assert_eq!(small.auto_max_tokens(), 1_536);
        small.max_tokens = small.auto_max_tokens();
        assert_eq!(small.prompt_budget(), 9_984);

        let mut tiny = Governor::new(
            ModelInfo {
                model: "test".to_string(),
                n_ctx: 4_096,
                slots: 1,
            },
            4_096,
            0,
        );
        assert_eq!(tiny.auto_max_tokens(), 512);
        tiny.max_tokens = tiny.auto_max_tokens();
        assert_eq!(tiny.prompt_budget(), 3_072);
    }

    #[test]
    fn truncates_oversized_current_input() {
        let mut messages = vec![
            Message::system("system"),
            Message::user("x".repeat(100_000)),
        ];
        let governor = Governor::new(
            ModelInfo {
                model: "test".to_string(),
                n_ctx: 4096,
                slots: 1,
            },
            4096,
            256,
        );
        let report = governor.fit(&mut messages, &[]);
        assert!(report.truncated_user);
        assert!(messages[1].content.as_ref().unwrap().chars().count() < 100_000);
    }
}
