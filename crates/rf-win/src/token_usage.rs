//! Local-first, multi-app & multi-account AI token usage tracker for **EasyIsland**.
//!
//! Design:
//! - Supports multiple apps (`ClaudeCode`, `CodexCli`, `GeminiCli`, `Antigravity`, `Cursor`, APIs, `Custom`)
//!   AND multiple labeled accounts per app (e.g., `Claude Code · Personal`, `Claude Code · Work`).
//! - Zero network calls by default: parses local JSONL session logs (Claude Code, Codex CLI) and
//!   a drop-in local hook file (`%LOCALAPPDATA%\EasyShell\token_usage_hook.jsonl`) so any app or
//!   script can report token usage safely.
//! - Stores zero plaintext API keys in `token_usage.json`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    ClaudeCode,
    CodexCli,
    GeminiCli,
    Antigravity,
    Cursor,
    OpenAiApi,
    AnthropicApi,
    GoogleApi,
    #[default]
    Custom,
}

impl ProviderKind {
    pub const ALL: [Self; 9] = [
        Self::ClaudeCode,
        Self::CodexCli,
        Self::GeminiCli,
        Self::Antigravity,
        Self::Cursor,
        Self::OpenAiApi,
        Self::AnthropicApi,
        Self::GoogleApi,
        Self::Custom,
    ];

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::CodexCli => "Codex CLI",
            Self::GeminiCli => "Gemini CLI",
            Self::Antigravity => "Antigravity",
            Self::Cursor => "Cursor",
            Self::OpenAiApi => "OpenAI API",
            Self::AnthropicApi => "Anthropic API",
            Self::GoogleApi => "Google AI",
            Self::Custom => "Custom",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude",
            Self::CodexCli => "Codex",
            Self::GeminiCli => "Gemini",
            Self::Antigravity => "AGY",
            Self::Cursor => "Cursor",
            Self::OpenAiApi => "OpenAI",
            Self::AnthropicApi => "Anth",
            Self::GoogleApi => "Google",
            Self::Custom => "AI",
        }
    }

    pub fn from_tag(tag: &str) -> Self {
        match tag.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude_code" | "claude-code" => Self::ClaudeCode,
            "codex" | "codex_cli" | "codex-cli" => Self::CodexCli,
            "gemini" | "gemini_cli" | "gemini-cli" => Self::GeminiCli,
            "antigravity" | "agy" => Self::Antigravity,
            "cursor" => Self::Cursor,
            "openai" | "openai_api" => Self::OpenAiApi,
            "anthropic" | "anthropic_api" => Self::AnthropicApi,
            "google" | "google_api" => Self::GoogleApi,
            _ => Self::Custom,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AccountSource {
    LocalLog { path: String },
    JsonHook { path: String },
    ApiEndpoint { url: String },
    Manual,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageAccount {
    pub id: String,
    pub provider: ProviderKind,
    /// User-chosen label to distinguish multiple accounts of the same app (e.g., "Work", "Personal").
    pub label: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub source: AccountSource,
    #[serde(default)]
    pub daily_budget_tokens: Option<u64>,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageRecord {
    pub id: String,
    pub account_id: String,
    pub provider: ProviderKind,
    pub account_label: String,
    #[serde(default)]
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default)]
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub cache_write_tokens: u64,
    pub timestamp_unix: u64,
}

impl UsageRecord {
    /// Active uncached tokens (uncached input + output + cache writes).
    /// Cached context re-reads (`cache_read_tokens`) are tracked separately so 100M+ prompt KV cache
    /// hits do not inflate the active token counter or double-count OpenAI's inclusive `input_tokens`.
    pub fn total_tokens(&self) -> u64 {
        self.input_tokens
            .saturating_add(self.output_tokens)
            .saturating_add(self.cache_write_tokens)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AccountTotal {
    pub account_id: String,
    pub provider: ProviderKind,
    pub label: String,
    /// Rolling 5-hour window tokens (`now - 5h`).
    pub window_5h_tokens: u64,
    /// Rolling 24-hour window tokens (`now - 24h`).
    pub today_tokens: u64,
    /// Rolling 7-day window tokens (`now - 7d`).
    pub week_tokens: u64,
    /// Rolling 30-day window tokens (`now - 30d`).
    pub month_tokens: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_tokens: u64,
    pub daily_budget_tokens: Option<u64>,
    /// Primary (5-hour) rate-limit usage percent when reported by provider logs (e.g. Codex CLI).
    pub rate_limit_percent: Option<f32>,
    /// Secondary (7-day) rate-limit usage percent when reported by provider logs (e.g. Codex CLI).
    pub rate_limit_7d_percent: Option<f32>,
    /// Unix timestamp when the 5-hour window resets (if reported).
    pub reset_5h_unix: Option<u64>,
    /// Unix timestamp when the 7-day window resets (if reported).
    pub reset_7d_unix: Option<u64>,
    /// Honest local session/conversation count for providers (like Antigravity) whose
    /// desktop store does not write raw per-message JSONL token counts locally.
    pub session_count: Option<usize>,
}

impl AccountTotal {
    pub fn budget_fraction(&self) -> Option<f32> {
        let b = self.daily_budget_tokens.filter(|&b| b > 0)?;
        Some((self.today_tokens as f64 / b as f64).clamp(0.0, 1.5) as f32)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UsageSummary {
    pub window_5h_total: u64,
    pub today_total: u64,
    pub week_total: u64,
    pub month_total: u64,
    pub accounts: Vec<AccountTotal>,
    pub active_app_count: usize,
    pub top_provider: Option<ProviderKind>,
    pub codex_rate_limit_percent: Option<f32>,
    pub codex_rate_limit_7d_percent: Option<f32>,
    pub codex_reset_5h_unix: Option<u64>,
    pub codex_reset_7d_unix: Option<u64>,
}

const CURRENT_SCHEMA_VERSION: u32 = 2;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TokenUsageStore {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub accounts: Vec<UsageAccount>,
    #[serde(default)]
    pub records: Vec<UsageRecord>,
}

const MAX_RECORDS: usize = 5_000;

impl TokenUsageStore {
    pub fn add_account(&mut self, account: UsageAccount) -> bool {
        if self.accounts.iter().any(|a| a.id == account.id) {
            return false;
        }
        self.accounts.push(account);
        true
    }

    pub fn remove_account(&mut self, account_id: &str) -> bool {
        let before = self.accounts.len();
        self.accounts.retain(|a| a.id != account_id);
        self.records.retain(|r| r.account_id != account_id);
        self.accounts.len() != before
    }

    /// Inserts a usage record, deduplicating by `record.id`.
    pub fn record(&mut self, rec: UsageRecord) -> bool {
        if rec.id.trim().is_empty() || rec.total_tokens() == 0 {
            return false;
        }
        if self.records.iter().any(|r| r.id == rec.id) {
            return false;
        }
        self.records.push(rec);
        if self.records.len() > MAX_RECORDS {
            let excess = self.records.len() - MAX_RECORDS;
            self.records.drain(0..excess);
        }
        true
    }

    /// Summarizes token usage per account (5h, 24h, 7d, 30d rolling windows).
    pub fn summarize(&self, now_unix: u64) -> UsageSummary {
        let win_5h_start = now_unix.saturating_sub(5 * 3_600);
        let day_start = now_unix.saturating_sub(86_400);
        let week_start = now_unix.saturating_sub(7 * 86_400);
        let month_start = now_unix.saturating_sub(30 * 86_400);
        let mut by_account: HashMap<String, AccountTotal> = HashMap::new();
        let mut by_provider: HashMap<ProviderKind, u64> = HashMap::new();

        for acc in &self.accounts {
            if !acc.enabled {
                continue;
            }
            by_account.insert(
                acc.id.clone(),
                AccountTotal {
                    account_id: acc.id.clone(),
                    provider: acc.provider,
                    label: acc.label.clone(),
                    daily_budget_tokens: acc.daily_budget_tokens,
                    ..Default::default()
                },
            );
        }

        let mut window_5h_total = 0u64;
        let mut today_total = 0u64;
        let mut week_total = 0u64;
        let mut month_total = 0u64;
        for rec in &self.records {
            if rec.timestamp_unix < month_start {
                continue;
            }
            let total = rec.total_tokens();
            let entry = by_account.entry(rec.account_id.clone()).or_insert_with(|| AccountTotal {
                account_id: rec.account_id.clone(),
                provider: rec.provider,
                label: rec.account_label.clone(),
                ..Default::default()
            });
            entry.month_tokens = entry.month_tokens.saturating_add(total);
            month_total = month_total.saturating_add(total);
            if rec.timestamp_unix >= week_start {
                entry.week_tokens = entry.week_tokens.saturating_add(total);
                week_total = week_total.saturating_add(total);
            }
            if rec.timestamp_unix >= day_start {
                entry.today_tokens = entry.today_tokens.saturating_add(total);
                entry.input_tokens = entry.input_tokens.saturating_add(rec.input_tokens);
                entry.output_tokens = entry.output_tokens.saturating_add(rec.output_tokens);
                entry.cache_tokens = entry
                    .cache_tokens
                    .saturating_add(rec.cache_read_tokens)
                    .saturating_add(rec.cache_write_tokens);
                today_total = today_total.saturating_add(total);
                *by_provider.entry(rec.provider).or_insert(0) += total;
            }
            if rec.timestamp_unix >= win_5h_start {
                entry.window_5h_tokens = entry.window_5h_tokens.saturating_add(total);
                window_5h_total = window_5h_total.saturating_add(total);
            }
        }

        let mut accounts: Vec<AccountTotal> = by_account.into_values().collect();
        accounts.sort_by(|a, b| b.today_tokens.cmp(&a.today_tokens).then_with(|| b.week_tokens.cmp(&a.week_tokens)));
        let active_app_count = by_provider.len();
        let top_provider = by_provider.into_iter().max_by_key(|(_, n)| *n).map(|(p, _)| p);

        UsageSummary {
            window_5h_total,
            today_total,
            week_total,
            month_total,
            accounts,
            active_app_count,
            top_provider,
            codex_rate_limit_percent: None,
            codex_rate_limit_7d_percent: None,
            codex_reset_5h_unix: None,
            codex_reset_7d_unix: None,
        }
    }

    pub fn save_to_path(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, path)
    }

    pub fn load_from_path(path: &Path) -> std::io::Result<Self> {
        let bytes = std::fs::read(path)?;
        serde_json::from_slice(&bytes)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }
}

/// Parses a single Claude Code JSONL session line containing `message.usage`.
pub fn parse_claude_jsonl_line(line: &str, account_id: &str, account_label: &str, fallback_ts: u64) -> Option<UsageRecord> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let usage = v.get("message").and_then(|m| m.get("usage")).or_else(|| v.get("usage"))?;
    let input = usage.get("input_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
    let output = usage.get("output_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
    let cache_read = usage.get("cache_read_input_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
    let cache_write = usage.get("cache_creation_input_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
    if input + output + cache_read + cache_write == 0 {
        return None;
    }
    let model = v
        .get("message")
        .and_then(|m| m.get("model"))
        .and_then(|x| x.as_str())
        .unwrap_or("claude")
        .to_string();
    let msg_id = v
        .get("uuid")
        .or_else(|| v.get("requestId"))
        .or_else(|| v.get("message").and_then(|m| m.get("id")))
        .and_then(|x| x.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("{fallback_ts}-{input}-{output}"));
    let ts = v
        .get("timestamp_unix")
        .and_then(|x| x.as_u64())
        .or_else(|| {
            v.get("timestamp")
                .and_then(|x| x.as_str())
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.timestamp().max(0) as u64)
        })
        .unwrap_or(fallback_ts);
    Some(UsageRecord {
        id: format!("claude:{account_id}:{msg_id}"),
        account_id: account_id.to_string(),
        provider: ProviderKind::ClaudeCode,
        account_label: account_label.to_string(),
        model,
        input_tokens: input,
        output_tokens: output,
        cache_read_tokens: cache_read,
        cache_write_tokens: cache_write,
        timestamp_unix: ts,
    })
}

/// Parses a single OpenAI Codex CLI JSONL line (`token_usage_record`).
///
/// Notes:
/// - Skips `event_msg` (`token_count`) summary lines for token accounting because Codex emits them
///   repeatedly alongside `token_usage_record` for the exact same turn without a `response_id`,
///   which previously double-counted every turn! (Rate limits are still parsed via `parse_codex_rate_limits`.)
/// - In OpenAI's API schema, `input_tokens` already includes `cached_input_tokens`; we store only the
///   uncached new input (`input_tokens - cached_input_tokens`) in `input_tokens` so cached context
///   re-reads are not conflated with freshly consumed tokens.
pub fn parse_codex_jsonl_line(line: &str, account_id: &str, account_label: &str, fallback_ts: u64) -> Option<UsageRecord> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    if v.get("type").and_then(|t| t.as_str()) == Some("event_msg") {
        return None;
    }
    let payload = v.get("payload");
    let usage = payload
        .and_then(|p| p.get("usage"))
        .or_else(|| payload.and_then(|p| p.get("info")).and_then(|i| i.get("last_token_usage")))
        .or_else(|| v.get("usage"))?;
    let raw_input = usage.get("input_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
    let output = usage.get("output_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
    let cache_read = usage.get("cached_input_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
    let cache_write = usage.get("cache_write_input_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
    let input = raw_input.saturating_sub(cache_read);
    if raw_input + output + cache_write == 0 {
        return None;
    }
    let model = payload
        .and_then(|p| p.get("model"))
        .or_else(|| v.get("model"))
        .and_then(|x| x.as_str())
        .unwrap_or("codex")
        .to_string();
    let ts = v
        .get("timestamp_unix")
        .and_then(|x| x.as_u64())
        .or_else(|| {
            v.get("timestamp")
                .and_then(|x| x.as_str())
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.timestamp().max(0) as u64)
        })
        .unwrap_or(fallback_ts);
    let id = payload
        .and_then(|p| p.get("response_id"))
        .or_else(|| v.get("id"))
        .and_then(|x| x.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("{ts}-{input}-{output}"));
    Some(UsageRecord {
        id: format!("codex:{account_id}:{id}"),
        account_id: account_id.to_string(),
        provider: ProviderKind::CodexCli,
        account_label: account_label.to_string(),
        model,
        input_tokens: input,
        output_tokens: output,
        cache_read_tokens: cache_read,
        cache_write_tokens: cache_write,
        timestamp_unix: ts,
    })
}

/// Extracts optional live rate-limit usage percent (`0..=100`) from a Codex `token_count` event line.
/// Parsed rate-limit snapshot from Codex CLI event logs (5h primary + 7d secondary windows).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CodexRateLimits {
    pub primary_percent: Option<f32>,
    pub secondary_percent: Option<f32>,
    pub primary_reset_unix: Option<u64>,
    pub secondary_reset_unix: Option<u64>,
}

pub fn parse_codex_rate_limits(line: &str) -> Option<CodexRateLimits> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let rl = v.get("payload")?.get("rate_limits")?;
    let primary = rl.get("primary");
    let secondary = rl.get("secondary");
    let primary_percent = primary
        .and_then(|p| p.get("used_percent"))
        .and_then(|x| x.as_f64())
        .map(|p| (p as f32).clamp(0.0, 100.0));
    let secondary_percent = secondary
        .and_then(|s| s.get("used_percent"))
        .and_then(|x| x.as_f64())
        .map(|p| (p as f32).clamp(0.0, 100.0));
    let primary_reset_unix = primary
        .and_then(|p| p.get("resets_at"))
        .and_then(|x| x.as_u64());
    let secondary_reset_unix = secondary
        .and_then(|s| s.get("resets_at"))
        .and_then(|x| x.as_u64());
    (primary_percent.is_some() || secondary_percent.is_some()).then_some(CodexRateLimits {
        primary_percent,
        secondary_percent,
        primary_reset_unix,
        secondary_reset_unix,
    })
}

pub fn parse_codex_rate_limit_percent(line: &str) -> Option<f32> {
    parse_codex_rate_limits(line)?.primary_percent
}

/// Parses a generic local hook JSONL line emitted by any app or script:
/// `{"provider":"gemini_cli","account":"Work","model":"gemini-2.5-pro","input_tokens":500,"output_tokens":200,"timestamp_unix":123,"id":"evt-1"}`
pub fn parse_hook_jsonl_line(line: &str, fallback_ts: u64) -> Option<UsageRecord> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let provider_tag = v.get("provider").and_then(|x| x.as_str()).unwrap_or("custom");
    let provider = ProviderKind::from_tag(provider_tag);
    let account_label = v
        .get("account")
        .and_then(|x| x.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Default")
        .to_string();
    let input = v.get("input_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
    let output = v.get("output_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
    let cache_read = v.get("cache_read_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
    let cache_write = v.get("cache_write_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
    if input + output + cache_read + cache_write == 0 {
        return None;
    }
    let ts = v.get("timestamp_unix").and_then(|x| x.as_u64()).unwrap_or(fallback_ts);
    let account_id = format!("{}:{}", provider.short_label().to_ascii_lowercase(), account_label.to_ascii_lowercase().replace(' ', "_"));
    let id = v
        .get("id")
        .and_then(|x| x.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("hook:{account_id}:{ts}:{input}:{output}"));
    Some(UsageRecord {
        id,
        account_id,
        provider,
        account_label,
        model: v.get("model").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        input_tokens: input,
        output_tokens: output,
        cache_read_tokens: cache_read,
        cache_write_tokens: cache_write,
        timestamp_unix: ts,
    })
}

pub fn default_store_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("EasyShell").join("token_usage.json"))
}

pub fn default_hook_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("EasyShell").join("token_usage_hook.jsonl"))
}

/// Discovers standard local AI CLI log directories on this machine (including env overrides).
pub fn discover_local_accounts() -> Vec<UsageAccount> {
    let mut out = Vec::new();
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    if let Some(ref home) = home {
        let claude_root = std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".claude"));
        let claude = claude_root.join("projects");
        if claude.is_dir() {
            out.push(UsageAccount {
                id: "claude_code:default".into(),
                provider: ProviderKind::ClaudeCode,
                label: "Default".into(),
                enabled: true,
                source: AccountSource::LocalLog { path: claude.to_string_lossy().into_owned() },
                daily_budget_tokens: None,
            });
        }
        let codex_root = std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".codex"));
        let codex = codex_root.join("sessions");
        if codex.is_dir() {
            out.push(UsageAccount {
                id: "codex_cli:default".into(),
                provider: ProviderKind::CodexCli,
                label: "Default".into(),
                enabled: true,
                source: AccountSource::LocalLog { path: codex.to_string_lossy().into_owned() },
                daily_budget_tokens: None,
            });
        }
        let gemini_root = std::env::var_os("GEMINI_CLI_HOME")
            .or_else(|| std::env::var_os("GEMINI_HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".gemini"));
        let gemini = gemini_root.join("tmp");
        if gemini.is_dir() {
            out.push(UsageAccount {
                id: "gemini_cli:default".into(),
                provider: ProviderKind::GeminiCli,
                label: "Default".into(),
                enabled: true,
                source: AccountSource::LocalLog { path: gemini.to_string_lossy().into_owned() },
                daily_budget_tokens: None,
            });
        }
        let agy_root = gemini_root.join("antigravity");
        if agy_root.is_dir() {
            out.push(UsageAccount {
                id: "antigravity:local".into(),
                provider: ProviderKind::Antigravity,
                label: "Local".into(),
                enabled: true,
                source: AccountSource::LocalLog { path: agy_root.to_string_lossy().into_owned() },
                daily_budget_tokens: None,
            });
        }
    }
    if let Some(hook) = default_hook_path() {
        out.push(UsageAccount {
            id: "hook:local".into(),
            provider: ProviderKind::Custom,
            label: "Local Hook".into(),
            enabled: true,
            source: AccountSource::JsonHook { path: hook.to_string_lossy().into_owned() },
            daily_budget_tokens: None,
        });
    }
    out
}

const MAX_LOG_FILES_PER_ACCOUNT: usize = 12;
const MAX_TAIL_BYTES: u64 = 256 * 1024;

fn collect_jsonl_files(root: &Path, out: &mut Vec<(std::time::SystemTime, PathBuf)>, depth: usize) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_jsonl_files(&path, out, depth + 1);
        } else if path.extension().and_then(|s| s.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("jsonl")) {
            let mtime = entry.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            out.push((mtime, path));
        }
    }
}

fn read_tail_utf8(path: &Path, max_bytes: u64) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(max_bytes);
    let _ = f.seek(SeekFrom::Start(start));
    let mut buf = Vec::with_capacity((len - start).min(max_bytes) as usize);
    f.read_to_end(&mut buf).ok()?;
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if start > 0
        && let Some(pos) = text.find('\n')
    {
        text.drain(..=pos);
    }
    Some(text)
}

/// Scans a local AI CLI log folder (newest files, bounded tail bytes) into `store`.
/// Returns `(records_added, latest_codex_rate_limits)`.
pub fn scan_local_log_dir(
    store: &mut TokenUsageStore,
    account: &UsageAccount,
    dir: &Path,
    now_unix: u64,
) -> (usize, Option<CodexRateLimits>) {
    let mut files = Vec::new();
    collect_jsonl_files(dir, &mut files, 0);
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.truncate(MAX_LOG_FILES_PER_ACCOUNT);
    let mut added = 0usize;
    let mut rate_limit: Option<CodexRateLimits> = None;
    for (_, path) in files {
        let Some(text) = read_tail_utf8(&path, MAX_TAIL_BYTES) else {
            continue;
        };
        for line in text.lines() {
            match account.provider {
                ProviderKind::ClaudeCode => {
                    if let Some(rec) = parse_claude_jsonl_line(line, &account.id, &account.label, now_unix)
                        && store.record(rec)
                    {
                        added += 1;
                    }
                }
                ProviderKind::CodexCli => {
                    if let Some(rl) = parse_codex_rate_limits(line) {
                        rate_limit = Some(rl);
                    }
                    if let Some(rec) = parse_codex_jsonl_line(line, &account.id, &account.label, now_unix)
                        && store.record(rec)
                    {
                        added += 1;
                    }
                }
                _ => {
                    if let Some(rec) = parse_hook_jsonl_line(line, now_unix)
                        && store.record(rec)
                    {
                        added += 1;
                    }
                }
            }
        }
    }
    (added, rate_limit)
}

/// Adds a user-labeled account (e.g., multiple accounts for the same provider) to the local store.
pub fn add_account_to_store(provider: ProviderKind, label: &str, daily_budget_tokens: Option<u64>) -> Option<UsageAccount> {
    let path = default_store_path()?;
    let mut store = TokenUsageStore::load_from_path(&path).unwrap_or_default();
    if store.accounts.is_empty() {
        store.accounts = discover_local_accounts();
    }
    let clean_label = if label.trim().is_empty() { "Account" } else { label.trim() };
    let slug: String = clean_label
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let id = format!("{}:{slug}:{}", provider.short_label().to_ascii_lowercase(), store.accounts.len() + 1);
    let acc = UsageAccount {
        id,
        provider,
        label: clean_label.to_string(),
        enabled: true,
        source: AccountSource::Manual,
        daily_budget_tokens,
    };
    store.add_account(acc.clone());
    let _ = store.save_to_path(&path);
    Some(acc)
}

/// Removes an account and its records from the persisted local store.
pub fn remove_account_from_store(account_id: &str) -> bool {
    let Some(path) = default_store_path() else {
        return false;
    };
    let mut store = TokenUsageStore::load_from_path(&path).unwrap_or_default();
    let removed = store.remove_account(account_id);
    if removed {
        let _ = store.save_to_path(&path);
    }
    removed
}

/// Counts local Antigravity conversation sessions under `<root>/brain` or `<root>/conversations`
/// without fabricating token counts.
pub fn count_antigravity_sessions(dir: &Path) -> Option<usize> {
    let brain = dir.join("brain");
    if brain.is_dir() {
        let count = std::fs::read_dir(&brain)
            .ok()?
            .flatten()
            .filter(|e| {
                let p = e.path();
                p.is_dir()
                    && e.file_name()
                        .to_str()
                        .is_some_and(|n| !n.starts_with('.') && n != "temp")
            })
            .count();
        return Some(count);
    }
    let convs = dir.join("conversations");
    if convs.is_dir() {
        let count = std::fs::read_dir(&convs)
            .ok()?
            .flatten()
            .filter(|e| e.path().is_file())
            .count();
        return Some(count);
    }
    None
}

/// Reads the persisted store (or initializes with discovered local accounts), tails local
/// Claude Code / Codex CLI / Gemini CLI / Antigravity logs, and ingests any hook lines.
/// Call off the UI thread.
pub fn load_and_summarize() -> UsageSummary {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut store = default_store_path()
        .and_then(|p| TokenUsageStore::load_from_path(&p).ok())
        .unwrap_or_default();
    let mut changed = false;
    if store.schema_version < CURRENT_SCHEMA_VERSION {
        // Purge legacy v1 Codex records that double-counted `token_count` events while keeping
        // hook records (whose `total_tokens()` now cleanly excludes `cache_read_tokens`).
        store.records.retain(|r| !r.id.starts_with("codex:"));
        store.schema_version = CURRENT_SCHEMA_VERSION;
        changed = true;
    }
    let discovered = discover_local_accounts();
    if store.accounts.is_empty() {
        store.accounts = discovered;
    } else {
        // Ensure newly supported local apps (e.g. Antigravity) appear even on existing stores.
        for acc in discovered {
            if acc.provider == ProviderKind::Antigravity
                && !store.accounts.iter().any(|a| a.provider == ProviderKind::Antigravity)
            {
                store.accounts.push(acc);
            }
        }
    }
    let mut codex_rl: Option<CodexRateLimits> = None;
    let mut agy_sessions: HashMap<String, usize> = HashMap::new();
    let accounts_snapshot = store.accounts.clone();
    for acc in &accounts_snapshot {
        if !acc.enabled {
            continue;
        }
        if let AccountSource::LocalLog { ref path } = acc.source {
            let dir = Path::new(path);
            if dir.is_dir() {
                if acc.provider == ProviderKind::Antigravity
                    && let Some(cnt) = count_antigravity_sessions(dir)
                {
                    agy_sessions.insert(acc.id.clone(), cnt);
                }
                let (added, rl) = scan_local_log_dir(&mut store, acc, dir, now);
                if added > 0 {
                    changed = true;
                }
                if rl.is_some() {
                    codex_rl = rl;
                }
            }
        }
    }
    if let Some(hook_path) = default_hook_path()
        && let Ok(text) = std::fs::read_to_string(&hook_path)
    {
        for line in text.lines() {
            if let Some(rec) = parse_hook_jsonl_line(line, now)
                && store.record(rec)
            {
                changed = true;
            }
        }
    }
    if changed
        && let Some(path) = default_store_path()
    {
        let _ = store.save_to_path(&path);
    }
    let mut sum = store.summarize(now);
    if let Some(rl) = codex_rl {
        sum.codex_rate_limit_percent = rl.primary_percent;
        sum.codex_rate_limit_7d_percent = rl.secondary_percent;
        sum.codex_reset_5h_unix = rl.primary_reset_unix;
        sum.codex_reset_7d_unix = rl.secondary_reset_unix;
        for acc in &mut sum.accounts {
            if acc.provider == ProviderKind::CodexCli {
                acc.rate_limit_percent = rl.primary_percent;
                acc.rate_limit_7d_percent = rl.secondary_percent;
                acc.reset_5h_unix = rl.primary_reset_unix;
                acc.reset_7d_unix = rl.secondary_reset_unix;
            }
        }
    }
    for acc in &mut sum.accounts {
        if let Some(&cnt) = agy_sessions.get(&acc.account_id) {
            acc.session_count = Some(cnt);
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_multiple_accounts_of_same_app_and_computes_budget() {
        let mut s = TokenUsageStore::default();
        s.add_account(UsageAccount {
            id: "claude:personal".into(),
            provider: ProviderKind::ClaudeCode,
            label: "Personal".into(),
            enabled: true,
            source: AccountSource::Manual,
            daily_budget_tokens: Some(10_000),
        });
        s.add_account(UsageAccount {
            id: "claude:work".into(),
            provider: ProviderKind::ClaudeCode,
            label: "Work".into(),
            enabled: true,
            source: AccountSource::Manual,
            daily_budget_tokens: Some(100_000),
        });
        assert!(s.record(UsageRecord {
            id: "r1".into(),
            account_id: "claude:personal".into(),
            provider: ProviderKind::ClaudeCode,
            account_label: "Personal".into(),
            model: "sonnet".into(),
            input_tokens: 3_000,
            output_tokens: 2_000,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            timestamp_unix: 100_000,
        }));
        assert!(s.record(UsageRecord {
            id: "r2".into(),
            account_id: "claude:work".into(),
            provider: ProviderKind::ClaudeCode,
            account_label: "Work".into(),
            model: "opus".into(),
            input_tokens: 20_000,
            output_tokens: 5_000,
            cache_read_tokens: 10_000,
            cache_write_tokens: 0,
            timestamp_unix: 100_050,
        }));
        // Duplicate ID ignored.
        assert!(!s.record(UsageRecord {
            id: "r2".into(),
            account_id: "claude:work".into(),
            provider: ProviderKind::ClaudeCode,
            account_label: "Work".into(),
            model: "opus".into(),
            input_tokens: 999,
            output_tokens: 0,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            timestamp_unix: 100_051,
        }));

        let sum = s.summarize(100_100);
        // Active uncached tokens: 5,000 (Personal) + 25,000 (Work) = 30,000; 10,000 cache_read is excluded from spent total.
        assert_eq!(sum.today_total, 30_000);
        assert_eq!(sum.active_app_count, 1);
        assert_eq!(sum.accounts.len(), 2);
        assert_eq!(sum.accounts[0].label, "Work");
        assert_eq!(sum.accounts[0].today_tokens, 25_000);
        assert_eq!(sum.accounts[0].cache_tokens, 10_000);
        assert_eq!(sum.accounts[1].label, "Personal");
        assert_eq!(sum.accounts[1].budget_fraction(), Some(0.5));
    }

    #[test]
    fn parses_claude_codex_and_hook_jsonl_lines() {
        let claude = r#"{"uuid":"u1","timestamp":"2026-12-31T05:00:00Z","message":{"model":"claude-sonnet-4","usage":{"input_tokens":120,"output_tokens":80,"cache_read_input_tokens":50}}}"#;
        let rec = parse_claude_jsonl_line(claude, "acc1", "Work", 1).unwrap();
        assert_eq!(rec.provider, ProviderKind::ClaudeCode);
        assert_eq!(rec.total_tokens(), 200);
        assert_eq!(rec.cache_read_tokens, 50);

        let codex = r#"{"id":"c1","timestamp_unix":500,"payload":{"response_id":"resp-1","model":"gpt-5-codex","usage":{"input_tokens":300,"output_tokens":100,"cached_input_tokens":20,"cache_write_input_tokens":10}}}"#;
        let rec = parse_codex_jsonl_line(codex, "acc2", "Team", 1).unwrap();
        assert_eq!(rec.provider, ProviderKind::CodexCli);
        assert_eq!(rec.model, "gpt-5-codex");
        // Uncached input = 300 - 20 = 280; + 100 output + 10 cache_write = 390 active tokens.
        assert_eq!(rec.input_tokens, 280);
        assert_eq!(rec.total_tokens(), 390);

        // `event_msg/token_count` duplicate summaries are skipped for token accounting (handled by `parse_codex_rate_limits`).
        let dup_event = r#"{"type":"event_msg","timestamp_unix":501,"payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":300,"output_tokens":100,"cached_input_tokens":20}}}}"#;
        assert!(parse_codex_jsonl_line(dup_event, "acc2", "Team", 1).is_none());

        let rl = r#"{"type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":42.5,"window_minutes":300}}}}"#;
        assert_eq!(parse_codex_rate_limit_percent(rl), Some(42.5));

        let hook = r#"{"provider":"gemini_cli","account":"Dev","model":"gemini-2.5-pro","input_tokens":1000,"output_tokens":500,"timestamp_unix":900,"id":"h1"}"#;
        let rec = parse_hook_jsonl_line(hook, 1).unwrap();
        assert_eq!(rec.provider, ProviderKind::GeminiCli);
        assert_eq!(rec.account_label, "Dev");
        assert_eq!(rec.total_tokens(), 1500);
    }

    #[test]
    fn store_roundtrips_json() {
        let dir = std::env::temp_dir().join(format!("easyshell_usage_test_{}", std::process::id()));
        let path = dir.join("token_usage.json");
        let mut s = TokenUsageStore::default();
        s.add_account(UsageAccount {
            id: "agy:main".into(),
            provider: ProviderKind::Antigravity,
            label: "Main".into(),
            enabled: true,
            source: AccountSource::Manual,
            daily_budget_tokens: Some(50_000),
        });
        s.save_to_path(&path).unwrap();
        let back = TokenUsageStore::load_from_path(&path).unwrap();
        assert_eq!(back.accounts.len(), 1);
        assert_eq!(back.accounts[0].provider, ProviderKind::Antigravity);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn counts_antigravity_brain_sessions_honestly() {
        let dir = std::env::temp_dir().join(format!("easyspace_agy_test_{}", std::process::id()));
        let brain = dir.join("brain");
        std::fs::create_dir_all(brain.join("conv-1")).unwrap();
        std::fs::create_dir_all(brain.join("conv-2")).unwrap();
        std::fs::create_dir_all(brain.join(".hidden")).unwrap();
        std::fs::create_dir_all(brain.join("temp")).unwrap();
        assert_eq!(count_antigravity_sessions(&dir), Some(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scans_local_claude_and_codex_log_dirs() {
        let dir = std::env::temp_dir().join(format!("easyshell_usage_scan_{}", std::process::id()));
        let codex_dir = dir.join("codex");
        let _ = std::fs::create_dir_all(&codex_dir);
        let line1 = r#"{"timestamp_unix":1000,"payload":{"response_id":"r1","model":"gpt-5-codex","usage":{"input_tokens":400,"output_tokens":100}}}"#;
        let line2 = r#"{"type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":37.0}}}}"#;
        std::fs::write(codex_dir.join("rollout-test.jsonl"), format!("{line1}\n{line2}\n")).unwrap();
        let mut store = TokenUsageStore::default();
        let acc = UsageAccount {
            id: "codex:local".into(),
            provider: ProviderKind::CodexCli,
            label: "Local".into(),
            enabled: true,
            source: AccountSource::LocalLog { path: codex_dir.to_string_lossy().into_owned() },
            daily_budget_tokens: None,
        };
        let (added, rl) = scan_local_log_dir(&mut store, &acc, &codex_dir, 1010);
        assert_eq!(added, 1);
        assert_eq!(rl.and_then(|r| r.primary_percent), Some(37.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_external_balance_schemas_and_burn_rate_pacing() {
        let deepseek = r#"{"is_available":true,"balance_infos":[{"currency":"USD","total_balance":"18.40"}]}"#;
        assert_eq!(parse_external_balance_json(deepseek), Some(ExternalBalance { balance: 18.40, currency: "USD".into(), label: "DeepSeek".into() }));

        let openrouter = r#"{"data":{"total_credits":50.0,"total_usage":12.25}}"#;
        let orb = parse_external_balance_json(openrouter).unwrap();
        assert!((orb.balance - 37.75).abs() < 1e-4 && orb.currency == "USD" && orb.label == "OpenRouter");

        let agy = r#"{"plan":"Pro","used_percent":62.5,"window_minutes":300}"#;
        let lim = parse_external_limit_percent(agy).unwrap();
        assert!((lim.0 - 62.5).abs() < 1e-4 && lim.1 == 300);

        // Burn-rate pacing: 60% used halfway (50%) through the window -> warning (projected 120%).
        let p = pace_status(60.0, 0.50);
        assert!(p.over_budget && (p.projected_pct - 120.0).abs() < 0.1);
        let ok = pace_status(25.0, 0.50);
        assert!(!ok.over_budget && (ok.projected_pct - 50.0).abs() < 0.1);
    }
}

/// Balance read from an external JSON payload (DeepSeek / OpenRouter / generic `{balance, currency}`).
#[derive(Clone, Debug, PartialEq)]
pub struct ExternalBalance {
    pub balance: f64,
    pub currency: String,
    pub label: String,
}

/// Parses DeepSeek balance API, OpenRouter credits API, or generic `{"balance": ..., "currency": ...}` JSON.
pub fn parse_external_balance_json(json: &str) -> Option<ExternalBalance> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    // DeepSeek: {"balance_infos":[{"currency":"USD","total_balance":"18.40"}]}
    if let Some(arr) = v.get("balance_infos").and_then(|x| x.as_array()) {
        let first = arr.first()?;
        let cur = first.get("currency").and_then(|x| x.as_str()).unwrap_or("USD").to_string();
        let bal = first
            .get("total_balance")
            .and_then(|x| x.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| x.as_f64()))?;
        return Some(ExternalBalance { balance: bal, currency: cur, label: "DeepSeek".into() });
    }
    // OpenRouter: {"data":{"total_credits":50.0,"total_usage":12.25}}
    if let Some(d) = v.get("data").and_then(|x| x.as_object()) {
        if let (Some(total), Some(used)) = (
            d.get("total_credits").and_then(|x| x.as_f64()),
            d.get("total_usage").and_then(|x| x.as_f64()),
        ) {
            return Some(ExternalBalance { balance: (total - used).max(0.0), currency: "USD".into(), label: "OpenRouter".into() });
        }
    }
    // Generic: {"balance": 12.40, "currency": "USD", "name": "..."}
    let bal = v.get("balance").and_then(|x| x.as_f64())?;
    let cur = v.get("currency").and_then(|x| x.as_str()).unwrap_or("USD").to_string();
    let label = v.get("name").and_then(|x| x.as_str()).unwrap_or("API").to_string();
    Some(ExternalBalance { balance: bal, currency: cur, label })
}

/// Parses `used_percent` + `window_minutes` from generic/Antigravity limit JSON (`agy usage --json`).
pub fn parse_external_limit_percent(json: &str) -> Option<(f32, u32)> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    if let (Some(pct), win) = (
        v.get("used_percent").and_then(|x| x.as_f64()),
        v.get("window_minutes").and_then(|x| x.as_u64()).unwrap_or(300) as u32,
    ) {
        return Some((pct.clamp(0.0, 100.0) as f32, win));
    }
    if let Some(first) = v.get("windows").and_then(|x| x.as_array()).and_then(|a| a.first()) {
        let used = first.get("used").and_then(|x| x.as_f64())?;
        let of = first.get("of").and_then(|x| x.as_f64());
        let pct = match of {
            Some(cap) if cap > 0.0 => (used / cap) * 100.0,
            _ => used,
        };
        let win = first.get("minutes").and_then(|x| x.as_u64()).unwrap_or(300) as u32;
        return Some((pct.clamp(0.0, 100.0) as f32, win));
    }
    None
}

/// Burn-rate pacing projection for a rolling usage window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaceStatus {
    pub projected_pct: f32,
    pub over_budget: bool,
}

/// Estimates end-of-window usage percentage given `used_pct` (`0..=100`) and elapsed fraction (`0..=1`).
pub fn pace_status(used_pct: f32, elapsed_fraction: f32) -> PaceStatus {
    let frac = elapsed_fraction.clamp(0.05, 1.0);
    let projected = (used_pct.max(0.0) / frac).min(999.0);
    PaceStatus { projected_pct: projected, over_budget: projected > 100.0 }
}
