//! Rattle-inspired Pure Rust contracts for:
//! - Read-only `/plan` mode + fail-closed tool gating + Markdown persistence
//! - Cross-session `/learn` Rules & Skills memory + review-before-save proposals
//! - BitPerfectStatic Frozen Prefix composition (Rules -> Plan -> Conversation)
//! - Device-disconnect detection & MCP JSON result formatting

use crate::types::{Message, Role};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const PINNED_RULES_HEADER: &str = "[LEARNED PERMANENT RULES — ALWAYS FOLLOW]";
const PINNED_PLAN_HEADER_DRAFT: &str = "[PINNED IMPLEMENTATION PLAN — DRAFT / READ-ONLY MODE]";
const PINNED_PLAN_HEADER_APPROVED: &str = "[PINNED IMPLEMENTATION PLAN — APPROVED]";
const MAX_INJECTED_RULES_CHARS: usize = 6_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlanStatus {
    Draft,
    Approved,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRecord {
    pub id: String,
    pub goal: String,
    pub status: PlanStatus,
    pub markdown: String,
    pub file_path: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnedSkillSummary {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub file_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingSkillDraft {
    pub name: String,
    pub description: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingLearnProposal {
    pub proposed_at: String,
    pub rules: Vec<String>,
    pub skills: Vec<PendingSkillDraft>,
    pub raw_markdown: String,
}

pub fn default_data_dir() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".harness-compact")
}

fn mutating_tool_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[_.\-/])(exec|execute|bash|shell|terminal|run|cmd|command|write|edit|patch|delete|remove|rm|create|update|insert|drop|push|commit|deploy|install|uninstall|kill|stop|start|send|post|put|mutate|modify|apply|move|rename|mkdir|chmod|chown|set|add|trash|archive|upload|reset|format|eval|eval_js|click|type|submit|reboot|power)(?:$|[_.\-/])")
            .expect("valid mutating_tool_re")
    })
}

fn readonly_tool_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[_.\-/])(read|get|list|ls|find|search|grep|glob|job|inspect|view|show|cat|stat|info|status|describe|analyze|disassemble|decompile|xref|xrefs|strings|symbols|functions|sections|headers|check|verify|diff|log|logs|decode|count|tree|outline|schema|version|help|dump|peek|ps)(?:$|[_.\-/])")
            .expect("valid readonly_tool_re")
    })
}

fn normalize_camel_boundaries(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 8);
    let mut prev_lower_or_digit = false;
    for ch in name.chars() {
        if ch.is_ascii_uppercase() && prev_lower_or_digit {
            out.push('_');
        }
        out.push(ch);
        prev_lower_or_digit = ch.is_ascii_lowercase() || ch.is_ascii_digit();
    }
    out
}

/// Fail-closed read-only tool gate for `/plan` mode:
/// A tool is allowed ONLY if it matches the read-only allowlist AND does NOT match the mutating denylist.
pub fn filter_read_only_tool_names(tool_names: &[String]) -> (Vec<String>, Vec<String>) {
    let mut allowed = Vec::new();
    let mut blocked = Vec::new();
    for name in tool_names {
        let normalized = normalize_camel_boundaries(name);
        let is_mut = mutating_tool_re().is_match(&normalized);
        let is_ro = readonly_tool_re().is_match(&normalized);
        if is_ro && !is_mut {
            allowed.push(name.clone());
        } else {
            blocked.push(name.clone());
        }
    }
    (allowed, blocked)
}

fn slugify(text: &str, fallback: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= 48 {
            break;
        }
    }
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed
    }
}

pub fn load_active_plan(data_dir: &Path) -> Option<PlanRecord> {
    let active_file = data_dir.join("plans").join("active-plan.json");
    let raw = fs::read_to_string(active_file).ok()?;
    let mut rec: PlanRecord = serde_json::from_str(&raw).ok()?;
    if !rec.file_path.is_empty()
        && let Ok(disk_md) = fs::read_to_string(&rec.file_path)
    {
        let trimmed = disk_md.trim();
        if !trimmed.is_empty() {
            rec.markdown = trimmed.to_string();
        }
    }
    Some(rec)
}

pub fn save_active_plan(
    data_dir: &Path,
    goal: &str,
    markdown: &str,
    status: PlanStatus,
) -> anyhow::Result<PlanRecord> {
    let plans_dir = data_dir.join("plans");
    fs::create_dir_all(&plans_dir)?;
    let existing = load_active_plan(data_dir);
    let now_iso = chrono::Utc::now().to_rfc3339();
    let now_ms = chrono::Utc::now().timestamp_millis();

    let reuse = existing.as_ref().is_some_and(|e| e.goal == goal);
    let id = if reuse {
        existing.as_ref().unwrap().id.clone()
    } else {
        format!("{now_ms}-{}", slugify(goal, "plan"))
    };
    let file_path = if reuse {
        existing.as_ref().unwrap().file_path.clone()
    } else {
        plans_dir.join(format!("{id}.md")).display().to_string()
    };

    let clean_md = markdown.trim().to_string();
    fs::write(&file_path, format!("{clean_md}\n"))?;

    let rec = PlanRecord {
        id,
        goal: goal.to_string(),
        status,
        markdown: clean_md,
        file_path,
        created_at: if reuse {
            existing.unwrap().created_at
        } else {
            now_iso.clone()
        },
        updated_at: now_iso,
    };
    fs::write(
        plans_dir.join("active-plan.json"),
        serde_json::to_string_pretty(&rec)?,
    )?;
    Ok(rec)
}

pub fn approve_active_plan(data_dir: &Path) -> Option<PlanRecord> {
    let mut rec = load_active_plan(data_dir)?;
    rec.status = PlanStatus::Approved;
    rec.updated_at = chrono::Utc::now().to_rfc3339();
    let active_file = data_dir.join("plans").join("active-plan.json");
    let _ = fs::write(
        active_file,
        serde_json::to_string_pretty(&rec).unwrap_or_default(),
    );
    Some(rec)
}

pub fn clear_active_plan(data_dir: &Path) -> bool {
    let active_file = data_dir.join("plans").join("active-plan.json");
    if active_file.exists() {
        fs::remove_file(active_file).is_ok()
    } else {
        false
    }
}

pub fn load_rules(data_dir: &Path) -> Vec<String> {
    let rules_file = data_dir.join("memory").join("rules.md");
    let Ok(raw) = fs::read_to_string(rules_file) else {
        return Vec::new();
    };
    raw.lines()
        .map(str::trim)
        .filter_map(|l| l.strip_prefix("- "))
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

pub fn save_rules(data_dir: &Path, rules: &[String]) -> anyhow::Result<usize> {
    let mem_dir = data_dir.join("memory");
    fs::create_dir_all(mem_dir.join("skills"))?;
    let mut deduped = Vec::new();
    let mut seen = HashSet::new();
    for r in rules {
        let clean: String = r.split_whitespace().collect::<Vec<_>>().join(" ");
        if clean.is_empty() {
            continue;
        }
        let key = clean.to_lowercase();
        if seen.insert(key) {
            deduped.push(clean);
        }
    }
    let mut out = String::from("# Silicon Harness — Learned Rules\n\n");
    for r in &deduped {
        out.push_str("- ");
        out.push_str(r);
        out.push('\n');
    }
    fs::write(mem_dir.join("rules.md"), out)?;
    Ok(deduped.len())
}

pub fn add_rule(data_dir: &Path, rule_text: &str) -> anyhow::Result<(bool, usize, PathBuf)> {
    let clean: String = rule_text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut current = load_rules(data_dir);
    let exists = current.iter().any(|r| r.eq_ignore_ascii_case(&clean));
    if !exists && !clean.is_empty() {
        current.push(clean.clone());
        let total = save_rules(data_dir, &current)?;
        return Ok((true, total, data_dir.join("memory").join("rules.md")));
    }
    Ok((false, current.len(), data_dir.join("memory").join("rules.md")))
}

pub fn remove_rule_by_index(data_dir: &Path, one_based_idx: usize) -> (Option<String>, usize) {
    let mut current = load_rules(data_dir);
    if one_based_idx == 0 || one_based_idx > current.len() {
        return (None, current.len());
    }
    let removed = current.remove(one_based_idx - 1);
    let _ = save_rules(data_dir, &current);
    (Some(removed), current.len())
}

pub fn clear_all_rules(data_dir: &Path) -> usize {
    let count = load_rules(data_dir).len();
    let _ = save_rules(data_dir, &[]);
    count
}

pub fn save_learned_skill(
    data_dir: &Path,
    name: &str,
    description: &str,
    body: &str,
) -> anyhow::Result<PathBuf> {
    let skills_dir = data_dir.join("memory").join("skills");
    fs::create_dir_all(&skills_dir)?;
    let slug = slugify(name, "skill");
    let file_path = skills_dir.join(format!("{slug}.md"));
    let clean_desc: String = description.split_whitespace().collect::<Vec<_>>().join(" ");
    let md = format!(
        "---\nname: {slug}\ndescription: {clean_desc}\n---\n\n{}\n",
        body.trim()
    );
    fs::write(&file_path, md)?;
    Ok(file_path)
}

pub fn list_learned_skills(data_dir: &Path) -> Vec<LearnedSkillSummary> {
    let skills_dir = data_dir.join("memory").join("skills");
    let Ok(entries) = fs::read_dir(&skills_dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("md"))
        .collect();
    paths.sort();

    let mut out = Vec::new();
    for p in paths {
        let slug = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("skill")
            .to_string();
        let raw = fs::read_to_string(&p).unwrap_or_default();
        let mut name = slug.clone();
        let mut description = String::new();
        for line in raw.lines() {
            if let Some(rest) = line.strip_prefix("name:") {
                name = rest.trim().to_string();
            } else if let Some(rest) = line.strip_prefix("description:") {
                description = rest.trim().to_string();
            }
        }
        out.push(LearnedSkillSummary {
            slug,
            name,
            description,
            file_path: p.display().to_string(),
        });
    }
    out
}

pub fn save_pending_proposal(
    data_dir: &Path,
    proposal: &PendingLearnProposal,
) -> anyhow::Result<()> {
    let mem_dir = data_dir.join("memory");
    fs::create_dir_all(&mem_dir)?;
    fs::write(
        mem_dir.join("pending-learn.json"),
        serde_json::to_string_pretty(proposal)?,
    )?;
    Ok(())
}

pub fn load_pending_proposal(data_dir: &Path) -> Option<PendingLearnProposal> {
    let pending_file = data_dir.join("memory").join("pending-learn.json");
    let raw = fs::read_to_string(pending_file).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn clear_pending_proposal(data_dir: &Path) {
    let pending_file = data_dir.join("memory").join("pending-learn.json");
    let _ = fs::remove_file(pending_file);
}

/// Composes the BitPerfectStatic Frozen Prefix in canonical Rattle order:
/// `Base System Prompt` -> `[LEARNED PERMANENT RULES]` -> `[PINNED IMPLEMENTATION PLAN]`
/// Zero dynamic timestamps — guarantees O(1) KV-cache prefix reuse across turns, `/compact`, & `/rescue`.
pub fn compose_frozen_prefix_messages(
    data_dir: &Path,
    messages: &[Message],
) -> Vec<Message> {
    let rules = load_rules(data_dir);
    let skills = list_learned_skills(data_dir);
    let plan = load_active_plan(data_dir);

    let mut sections: Vec<String> = Vec::new();

    if !rules.is_empty() || !skills.is_empty() {
        let mut block = String::from(PINNED_RULES_HEADER);
        for r in &rules {
            block.push_str("\n- ");
            block.push_str(r);
        }
        if !skills.is_empty() {
            block.push_str("\n\n[AVAILABLE LEARNED SKILLS (~/.harness-compact/memory/skills/)]");
            for s in &skills {
                block.push_str("\n- ");
                block.push_str(&s.name);
                block.push_str(": ");
                block.push_str(if s.description.is_empty() {
                    &s.file_path
                } else {
                    &s.description
                });
            }
        }
        if block.len() > MAX_INJECTED_RULES_CHARS {
            block.truncate(MAX_INJECTED_RULES_CHARS);
            block.push_str("\n...[truncated to protect KV budget]");
        }
        sections.push(block);
    }

    if let Some(p) = &plan
        && !p.markdown.trim().is_empty()
    {
        let (header, directive) = match p.status {
            PlanStatus::Approved => (
                PINNED_PLAN_HEADER_APPROVED,
                "Follow this approved plan step-by-step and verify each milestone.",
            ),
            PlanStatus::Draft => (
                PINNED_PLAN_HEADER_DRAFT,
                "READ-ONLY PLAN MODE IS ACTIVE. Do NOT claim to have modified files or executed commands. Refine the plan until the user runs /plan approve.",
            ),
        };
        sections.push(format!("{header}\n{directive}\n\n{}", p.markdown.trim()));
    }

    if sections.is_empty() {
        return messages.to_vec();
    }

    let suffix = sections.join("\n\n");
    let mut out = messages.to_vec();
    if let Some(first) = out.first_mut()
        && first.role == Role::System
    {
        // Strip any prior injected blocks so composition is strictly idempotent
        let mut base = first.content.clone();
        for marker in [
            PINNED_RULES_HEADER,
            PINNED_PLAN_HEADER_DRAFT,
            PINNED_PLAN_HEADER_APPROVED,
        ] {
            if let Some(idx) = base.find(marker) {
                base.truncate(idx);
            }
        }
        let base_trimmed = base.trim_end();
        first.content = if base_trimmed.is_empty() {
            suffix
        } else {
            format!("{base_trimmed}\n\n{suffix}")
        };
        return out;
    }

    let mut prefixed = Vec::with_capacity(out.len() + 1);
    prefixed.push(Message::system(suffix));
    prefixed.extend(out);
    prefixed
}

/// Unwraps nested MCP JSON responses (`[{"type":"text","text":"{...}"}]`) into clean UI text.
pub fn format_tool_result_for_ui(raw: &str) -> String {
    fn try_pretty(s: &str) -> Option<String> {
        let trimmed = s.trim();
        if !(trimmed.starts_with('{') || trimmed.starts_with('[')) {
            return None;
        }
        let val: Value = serde_json::from_str(trimmed).ok()?;
        if let Value::Array(arr) = &val
            && arr.len() == 1
            && let Some(obj) = arr[0].as_object()
            && obj.get("type").and_then(Value::as_str) == Some("text")
            && let Some(inner) = obj.get("text").and_then(Value::as_str)
        {
            return Some(try_pretty(inner).unwrap_or_else(|| inner.trim().to_string()));
        }
        if let Some(obj) = val.as_object()
            && let Some(stdout) = obj.get("stdout").and_then(Value::as_str)
            && obj.len() <= 3
        {
            let mut out = String::new();
            if let Some(code) = obj.get("exit_code") {
                out.push_str(&format!("exit_code: {code}\n"));
            }
            out.push_str(stdout);
            if let Some(stderr) = obj.get("stderr").and_then(Value::as_str)
                && !stderr.is_empty()
            {
                out.push_str("\nstderr:\n");
                out.push_str(stderr);
            }
            return Some(out.trim().to_string());
        }
        serde_json::to_string_pretty(&val).ok()
    }

    try_pretty(raw).unwrap_or_else(|| raw.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_tool_gating_is_fail_closed() {
        let tools: Vec<String> = [
            "read_file",
            "search_strings",
            "inspect_macho",
            "terminal_execute",
            "write_file",
            "radare2_cmd",
            "mystery_tool",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        let (allowed, blocked) = filter_read_only_tool_names(&tools);
        assert_eq!(allowed, vec!["read_file", "search_strings", "inspect_macho"]);
        assert_eq!(blocked.len(), 4);
    }

    #[test]
    fn frozen_prefix_composition_is_idempotent_and_ordered() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "silicon-harness-state-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).unwrap();
        add_rule(&tmp_dir, "Never commit secrets").unwrap();
        save_active_plan(&tmp_dir, "Ship Rust", "## Goal\nShip Rust", PlanStatus::Approved)
            .unwrap();

        let msgs = vec![Message::system("Base."), Message::user("Hi")];
        let c1 = compose_frozen_prefix_messages(&tmp_dir, &msgs);
        let c2 = compose_frozen_prefix_messages(&tmp_dir, &c1);
        assert_eq!(c1[0].content, c2[0].content);

        let rules_pos = c1[0].content.find(PINNED_RULES_HEADER).unwrap();
        let plan_pos = c1[0].content.find(PINNED_PLAN_HEADER_APPROVED).unwrap();
        assert!(rules_pos < plan_pos);
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn mcp_json_unwrapping_produces_clean_stdout() {
        let nested = r#"[{"type":"text","text":"{\"exit_code\":0,\"stdout\":\"ok\\nline2\"}"}]"#;
        assert_eq!(format_tool_result_for_ui(nested), "exit_code: 0\nok\nline2");
    }
}
