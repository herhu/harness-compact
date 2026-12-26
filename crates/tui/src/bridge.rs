use anyhow::Result;
use chrono::Local;
use serde::{Deserialize, Serialize};
use silicon_core::contracts::{CompactConfig, TokenBudget, estimate_messages_tokens};
use silicon_core::kv::normalize_for_kv;
use silicon_core::llm::LlmClient;
use silicon_core::lms_import::export_lms_rescued_conversation;
use silicon_core::memory::{
    CompactionParams, CompactionReport, LineageStore, StrategyKind,
    aggressive_prune_for_manual_compact, run_compaction,
};
use silicon_core::types::{Message, NoThinkStrategy};
use std::io::Read;
use std::path::PathBuf;

#[derive(Debug, Deserialize)]
pub struct PluginCompactRequest {
    pub messages: Vec<Message>,
    pub context_length: usize,
    #[serde(default = "default_true")]
    pub auto_compact: bool,
    #[serde(default = "default_trigger")]
    pub trigger_percent: u8,
    #[serde(default = "default_keep")]
    pub keep_recent_tokens: usize,
    #[serde(default)]
    pub force: bool,
    #[serde(default)]
    pub force_deep: bool,
    #[serde(default)]
    pub rescue_title: Option<String>,
    #[serde(default)]
    pub rescue_to_dir: Option<PathBuf>,
    #[serde(default = "default_base_url")]
    pub base_url: String,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub previous_summary: Option<String>,
    /// Optional summary already generated natively via LM Studio SDK (avoids HTTP auth inside plugins).
    #[serde(default)]
    pub prebuilt_summary: Option<String>,
}

fn default_true() -> bool {
    true
}
fn default_trigger() -> u8 {
    75
}
fn default_keep() -> usize {
    6_000
}
fn default_base_url() -> String {
    "http://127.0.0.1:1234/v1".to_string()
}

#[derive(Debug, Serialize)]
pub struct PluginCompactResponse {
    pub compacted: bool,
    pub messages: Vec<Message>,
    pub tokens_before: usize,
    pub tokens_after: usize,
    pub report: Option<CompactionReport>,
    pub rescued_conversation_path: Option<String>,
}

/// Ultra-fast JSON stdin/stdout bridge invoked directly by the thin LM Studio Desktop UI plugin!
/// - Normalizes KV prefix & strips `<think>` on every call (~0.2 ms)
/// - Runs `HybridThreeTier` (`1 ms` Tier-1 SoftToolPrune -> Tier-2 Summarize-by-Append -> Tier-3 Emergency Seal)
/// - Archives verbatim history into `~/.harness-compact/lineage.sqlite`
/// - Optionally writes a fresh ~5% context-ring `.conversation.json` straight into `~/.lmstudio/conversations/`!
pub async fn run_compact_stdin_bridge() -> Result<()> {
    let mut raw = String::new();
    std::io::stdin().read_to_string(&mut raw)?;
    let req: PluginCompactRequest = serde_json::from_str(&raw)?;

    let normalized = normalize_for_kv(&req.messages);
    let tokens_before = estimate_messages_tokens(&normalized);
    let cfg = CompactConfig::validated(req.auto_compact, req.trigger_percent, req.keep_recent_tokens);
    let budget = TokenBudget::auto_from_context(req.context_length.max(4_096), 0, cfg)
        .unwrap_or_else(|_| TokenBudget::new(req.context_length.max(4_096), 512, 0, 75).unwrap());

    let needs_compaction = req.force
        || req.force_deep
        || req.rescue_to_dir.is_some()
        || (cfg.auto_compact && tokens_before >= budget.trigger_tokens())
        || tokens_before > budget.usable_message_limit();

    if !needs_compaction {
        let resp = PluginCompactResponse {
            compacted: false,
            messages: normalized,
            tokens_before,
            tokens_after: tokens_before,
            report: None,
            rescued_conversation_path: None,
        };
        println!("{}", serde_json::to_string(&resp)?);
        return Ok(());
    }

    let data_dir = std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".harness-compact");
    let _ = std::fs::create_dir_all(&data_dir);
    let lineage = LineageStore::open_file(&data_dir.join("lineage.sqlite")).ok();

    let client = LlmClient::with_api_key(&req.base_url, req.api_key)?;
    let (final_msgs, report) = if let Some(summary_text) = &req.prebuilt_summary {
        let t0 = std::time::Instant::now();
        if let Some(store) = &lineage {
            let _ = store.archive_messages(None, &normalized);
            let _ = store.record_epoch(1, summary_text);
        }
        let (sys, _middle, tail) =
            silicon_core::memory::partition_history(&normalized, cfg.keep_recent_tokens);
        let mut out = Vec::new();
        if let Some(s) = sys {
            out.push(s);
        }
        out.push(Message::assistant(format!(
            "<compacted-state mode=\"deep\">\n{summary_text}\n</compacted-state>"
        )));
        out.extend(tail);
        let (sealed, used_emergency_rescue) =
            match silicon_core::contracts::BoundedPrompt::try_seal(out.clone(), budget) {
                Ok(b) => (b, false),
                Err(_) => (
                    silicon_core::contracts::BoundedPrompt::emergency_seal(out, budget),
                    true,
                ),
            };
        let tokens_after = sealed.estimated_tokens();
        let rep = CompactionReport {
            strategy: StrategyKind::LineageFts,
            tokens_before,
            tokens_after,
            latency_ms: t0.elapsed().as_secs_f64() * 1000.0,
            llm_calls: 1,
            used_emergency_rescue,
            summary_preview: summary_text.chars().take(400).collect(),
        };
        (sealed.into_messages(), rep)
    } else if req.force && !req.force_deep {
        let t0 = std::time::Instant::now();
        if let Some(store) = &lineage {
            let _ = store.archive_messages(None, &normalized);
        }
        let pruned = aggressive_prune_for_manual_compact(&normalized, cfg.keep_recent_tokens);
        let (sealed, used_emergency_rescue) =
            match silicon_core::contracts::BoundedPrompt::try_seal(pruned.clone(), budget) {
                Ok(b) => (b, false),
                Err(_) => (
                    silicon_core::contracts::BoundedPrompt::emergency_seal(pruned, budget),
                    true,
                ),
            };
        let tokens_after = sealed.estimated_tokens();
        let rep = CompactionReport {
            strategy: StrategyKind::HybridThreeTier,
            tokens_before,
            tokens_after,
            latency_ms: t0.elapsed().as_secs_f64() * 1000.0,
            llm_calls: 0,
            used_emergency_rescue,
            summary_preview: "[Manual HybridThreeTier prune — 0 LLM calls]".to_string(),
        };
        (sealed.into_messages(), rep)
    } else {
        let strategy = if req.force_deep {
            StrategyKind::LineageFts
        } else {
            StrategyKind::HybridThreeTier
        };
        let (sealed, rep) = run_compaction(
            &normalized,
            CompactionParams {
                strategy,
                budget,
                cfg,
                client: &client,
                model: &req.model,
                no_think: NoThinkStrategy::ReasoningEffortNone,
                lineage: lineage.as_ref(),
                previous_summary: req.previous_summary.as_deref(),
            },
        )
        .await;
        (sealed.into_messages(), rep)
    };
    let tokens_after = estimate_messages_tokens(&final_msgs);

    let mut rescued_conversation_path = None;
    if let Some(dir) = &req.rescue_to_dir {
        let ts = Local::now().timestamp_millis();
        let out_file = dir.join(format!("{ts}.conversation.json"));
        let title = req
            .rescue_title
            .as_deref()
            .unwrap_or("Silicon Harness Chat");
        if export_lms_rescued_conversation(title, &final_msgs, &out_file).is_ok() {
            rescued_conversation_path = Some(out_file.display().to_string());
        }
    }

    let resp = PluginCompactResponse {
        compacted: true,
        messages: final_msgs,
        tokens_before,
        tokens_after,
        report: Some(report),
        rescued_conversation_path,
    };
    println!("{}", serde_json::to_string(&resp)?);
    Ok(())
}
