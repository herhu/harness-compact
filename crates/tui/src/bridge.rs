use anyhow::Result;
use chrono::Local;
use serde::{Deserialize, Serialize};
use silicon_core::contracts::{CompactConfig, TokenBudget, estimate_messages_tokens};
use silicon_core::harness_state::{
    PendingLearnProposal, PlanStatus, add_rule, approve_active_plan, clear_active_plan,
    clear_all_rules, clear_pending_proposal, compose_frozen_prefix_messages, default_data_dir,
    filter_read_only_tool_names, format_tool_result_for_ui, list_learned_skills, load_active_plan,
    load_pending_proposal, load_rules, remove_rule_by_index, save_active_plan, save_learned_skill,
    save_pending_proposal,
};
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
    /// When true, injects `~/.harness-compact/memory/rules.md` + active `/plan` into Frozen Prefix before compacting.
    #[serde(default)]
    pub apply_harness_prefix: bool,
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

    let raw_msgs = if req.apply_harness_prefix {
        compose_frozen_prefix_messages(&default_data_dir(), &req.messages)
    } else {
        req.messages.clone()
    };
    let normalized = normalize_for_kv(&raw_msgs);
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

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum HarnessRpcRequest {
    PlanLoad,
    PlanSave {
        goal: String,
        markdown: String,
        status: PlanStatus,
    },
    PlanApprove,
    PlanClear,
    GateTools {
        tool_names: Vec<String>,
    },
    LearnList,
    LearnAddRule {
        rule: String,
    },
    LearnRemoveRule {
        index: usize,
    },
    LearnClearRules,
    LearnSaveProposal {
        proposal: PendingLearnProposal,
    },
    LearnCommitProposal,
    FormatToolResult {
        raw: String,
    },
}

/// Sub-millisecond Rust JSON-RPC bridge for `/plan`, `/learn`, tool gating, and UI formatting.
/// Keeps a single Rattle-contract source of truth in `~/.harness-compact/` shared by TUI & LM Studio UI.
pub fn run_harness_rpc_bridge() -> Result<()> {
    let mut raw = String::new();
    std::io::stdin().read_to_string(&mut raw)?;
    let req: HarnessRpcRequest = serde_json::from_str(&raw)?;
    let data_dir = default_data_dir();

    let val = match req {
        HarnessRpcRequest::PlanLoad => serde_json::json!({
            "plan": load_active_plan(&data_dir),
        }),
        HarnessRpcRequest::PlanSave {
            goal,
            markdown,
            status,
        } => {
            let rec = save_active_plan(&data_dir, &goal, &markdown, status)?;
            serde_json::json!({ "plan": rec })
        }
        HarnessRpcRequest::PlanApprove => serde_json::json!({
            "plan": approve_active_plan(&data_dir),
        }),
        HarnessRpcRequest::PlanClear => serde_json::json!({
            "cleared": clear_active_plan(&data_dir),
        }),
        HarnessRpcRequest::GateTools { tool_names } => {
            let (allowed, blocked) = filter_read_only_tool_names(&tool_names);
            serde_json::json!({ "allowed": allowed, "blocked": blocked })
        }
        HarnessRpcRequest::LearnList => {
            let rules = load_rules(&data_dir);
            let skills = list_learned_skills(&data_dir);
            let pending = load_pending_proposal(&data_dir);
            serde_json::json!({
                "rules": rules,
                "skills": skills,
                "pending": pending,
                "rulesFile": data_dir.join("memory").join("rules.md").display().to_string(),
                "skillsDir": data_dir.join("memory").join("skills").display().to_string(),
            })
        }
        HarnessRpcRequest::LearnAddRule { rule } => {
            let (added, total, file_path) = add_rule(&data_dir, &rule)?;
            serde_json::json!({
                "added": added,
                "total": total,
                "filePath": file_path.display().to_string(),
            })
        }
        HarnessRpcRequest::LearnRemoveRule { index } => {
            let (removed, remaining) = remove_rule_by_index(&data_dir, index);
            serde_json::json!({ "removed": removed, "remaining": remaining })
        }
        HarnessRpcRequest::LearnClearRules => {
            let cleared = clear_all_rules(&data_dir);
            clear_pending_proposal(&data_dir);
            serde_json::json!({ "cleared": cleared })
        }
        HarnessRpcRequest::LearnSaveProposal { proposal } => {
            save_pending_proposal(&data_dir, &proposal)?;
            serde_json::json!({ "saved": true })
        }
        HarnessRpcRequest::LearnCommitProposal => {
            let Some(pending) = load_pending_proposal(&data_dir) else {
                println!(
                    "{}",
                    serde_json::json!({ "committed": false, "addedRules": 0, "savedSkills": [] })
                );
                return Ok(());
            };
            let mut added_rules = 0usize;
            for r in &pending.rules {
                if add_rule(&data_dir, r)?.0 {
                    added_rules += 1;
                }
            }
            let mut saved_skills = Vec::new();
            for s in &pending.skills {
                let p = save_learned_skill(&data_dir, &s.name, &s.description, &s.body)?;
                saved_skills.push(p.display().to_string());
            }
            clear_pending_proposal(&data_dir);
            serde_json::json!({
                "committed": true,
                "addedRules": added_rules,
                "totalRules": load_rules(&data_dir).len(),
                "savedSkills": saved_skills,
                "rulesFile": data_dir.join("memory").join("rules.md").display().to_string(),
            })
        }
        HarnessRpcRequest::FormatToolResult { raw } => serde_json::json!({
            "formatted": format_tool_result_for_ui(&raw),
        }),
    };

    println!("{}", serde_json::to_string(&val)?);
    Ok(())
}
