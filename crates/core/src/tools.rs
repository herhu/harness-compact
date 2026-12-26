use crate::edit::apply_fuzzy_cascade;
use crate::memory::LineageStore;
use crate::safety::{check_hardline_floor, wrap_untrusted_tool_result};
use crate::skills::SkillRegistry;
use crate::types::ToolSpec;
use anyhow::{Result, bail};
use ignore::WalkBuilder;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalMode {
    /// Read-only: bash, write_file, and edit_file are structurally blocked.
    Plan,
    /// Interactive confirmation for side-effecting tools (bash, write, edit, mcp_call).
    Default,
    /// Auto-approves normal actions, EXCEPT the immutable 12-pattern Hardline Safety Floor.
    Yolo,
}

impl ApprovalMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ApprovalMode::Plan => "plan",
            ApprovalMode::Default => "default",
            ApprovalMode::Yolo => "yolo",
        }
    }

    pub fn is_mutating_tool(name: &str) -> bool {
        matches!(name, "bash" | "write_file" | "edit_file" | "mcp_call")
    }
}

pub fn core_tool_specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "read_file".into(),
            description: "Read lines from a local file with 1-based line numbers.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "offset": { "type": "integer", "description": "0-based start line (default 0)" },
                    "limit": { "type": "integer", "description": "Max lines to read (default 200)" }
                },
                "required": ["path"]
            }),
        },
        ToolSpec {
            name: "write_file".into(),
            description: "Create or overwrite a local file with full content.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "content": { "type": "string" }
                },
                "required": ["path", "content"]
            }),
        },
        ToolSpec {
            name: "edit_file".into(),
            description: "Replace a code snippet using FuzzyCascade (exact-first with 9-stage indentation/whitespace fallback).".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "old_string": { "type": "string" },
                    "new_string": { "type": "string" }
                },
                "required": ["path", "old_string", "new_string"]
            }),
        },
        ToolSpec {
            name: "grep_search".into(),
            description: "In-process ripgrep regex search respecting .gitignore (returns up to 50 matches).".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string" },
                    "path": { "type": "string", "description": "Directory or file to search (default '.')" }
                },
                "required": ["pattern"]
            }),
        },
        ToolSpec {
            name: "glob_files".into(),
            description: "List project files respecting .gitignore with optional substring filter.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "filter": { "type": "string", "description": "Optional filename/path substring" },
                    "path": { "type": "string", "description": "Root directory (default '.')" }
                }
            }),
        },
        ToolSpec {
            name: "bash".into(),
            description: "Run a shell command in the workspace (guarded by immutable hardline safety floor).".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "command": { "type": "string" }
                },
                "required": ["command"]
            }),
        },
        ToolSpec {
            name: "session_search".into(),
            description: "Search full archived conversation history via SQLite FTS5 BM25 (0 embeddings).".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "limit": { "type": "integer", "description": "Max hits (default 5)" }
                },
                "required": ["query"]
            }),
        },
        ToolSpec {
            name: "skill_read".into(),
            description: "Load the full SKILL.md instructions for an installed skill from <available_skills>.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string" }
                },
                "required": ["name"]
            }),
        },
    ]
}

fn resolve_path(cwd: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        cwd.join(p)
    }
}

fn truncate_output(s: String, max_chars: usize) -> String {
    if s.len() <= max_chars {
        return s;
    }
    let mut cut = max_chars;
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    format!(
        "{}\n...[output truncated at {max_chars} chars to protect local KV cache]",
        &s[..cut]
    )
}

pub async fn execute_core_tool(
    name: &str,
    args: &Value,
    cwd: &Path,
    mode: ApprovalMode,
    lineage: &LineageStore,
    skills: &SkillRegistry,
) -> Result<String> {
    if mode == ApprovalMode::Plan && ApprovalMode::is_mutating_tool(name) {
        bail!("Tool '{name}' is blocked in PLAN (read-only) mode. Switch with `/mode default` or `/mode yolo`.");
    }

    match name {
        "read_file" => {
            let raw_path = args["path"].as_str().unwrap_or("");
            let path = resolve_path(cwd, raw_path);
            let offset = args["offset"].as_u64().unwrap_or(0) as usize;
            let limit = args["limit"].as_u64().unwrap_or(200).min(800) as usize;
            let content = tokio::fs::read_to_string(&path).await?;
            let lines: Vec<String> = content
                .lines()
                .enumerate()
                .skip(offset)
                .take(limit)
                .map(|(i, l)| format!("{:4}: {l}", i + 1))
                .collect();
            Ok(truncate_output(lines.join("\n"), 16_000))
        }
        "write_file" => {
            let raw_path = args["path"].as_str().unwrap_or("");
            let content = args["content"].as_str().unwrap_or("");
            let path = resolve_path(cwd, raw_path);
            if let Some(parent) = path.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            tokio::fs::write(&path, content).await?;
            Ok(format!("Wrote {} bytes to {}", content.len(), path.display()))
        }
        "edit_file" => {
            let raw_path = args["path"].as_str().unwrap_or("");
            let old = args["old_string"].as_str().unwrap_or("");
            let new = args["new_string"].as_str().unwrap_or("");
            let path = resolve_path(cwd, raw_path);
            let current = tokio::fs::read_to_string(&path).await?;
            let res = apply_fuzzy_cascade(&current, old, new)?;
            tokio::fs::write(&path, &res.updated_content).await?;
            Ok(format!(
                "Edited {} (matched via {})",
                path.display(),
                res.matched_stage
            ))
        }
        "grep_search" => {
            let pattern = args["pattern"].as_str().unwrap_or("");
            let root = resolve_path(cwd, args["path"].as_str().unwrap_or("."));
            let re = Regex::new(pattern)?;
            let mut hits = Vec::new();
            for entry in WalkBuilder::new(&root).build().flatten() {
                if !entry.file_type().is_some_and(|ft| ft.is_file()) {
                    continue;
                }
                let fpath = entry.path().to_path_buf();
                if let Ok(text) = std::fs::read_to_string(&fpath) {
                    for (idx, line) in text.lines().enumerate() {
                        if re.is_match(line) {
                            hits.push(format!("{}:{}: {}", fpath.display(), idx + 1, line.trim_end()));
                            if hits.len() >= 50 {
                                break;
                            }
                        }
                    }
                }
                if hits.len() >= 50 {
                    break;
                }
            }
            if hits.is_empty() {
                Ok("No matches found.".to_string())
            } else {
                Ok(truncate_output(hits.join("\n"), 12_000))
            }
        }
        "glob_files" => {
            let filter = args["filter"].as_str().unwrap_or("").to_lowercase();
            let root = resolve_path(cwd, args["path"].as_str().unwrap_or("."));
            let mut files = Vec::new();
            for entry in WalkBuilder::new(&root).build().flatten() {
                if !entry.file_type().is_some_and(|ft| ft.is_file()) {
                    continue;
                }
                let s = entry.path().display().to_string();
                if filter.is_empty() || s.to_lowercase().contains(&filter) {
                    files.push(s);
                }
                if files.len() >= 150 {
                    break;
                }
            }
            Ok(files.join("\n"))
        }
        "bash" => {
            let cmd_str = args["command"].as_str().unwrap_or("");
            if let Err(reason) = check_hardline_floor(cmd_str) {
                bail!("{reason}");
            }
            let output = tokio::time::timeout(
                Duration::from_secs(60),
                Command::new("zsh")
                    .arg("-lc")
                    .arg(cmd_str)
                    .current_dir(cwd)
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .output(),
            )
            .await
            .map_err(|_| anyhow::anyhow!("bash command timed out after 60s"))??;
            let code = output.status.code().unwrap_or(-1);
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let raw = format!("exit={code}\nstdout:\n{stdout}\nstderr:\n{stderr}");
            Ok(wrap_untrusted_tool_result("bash", &truncate_output(raw, 12_000)))
        }
        "session_search" => {
            let q = args["query"].as_str().unwrap_or("");
            let limit = args["limit"].as_u64().unwrap_or(5).min(20) as usize;
            let hits = lineage.search(q, limit)?;
            Ok(serde_json::to_string_pretty(&hits)?)
        }
        "skill_read" => {
            let sname = args["name"].as_str().unwrap_or("");
            match skills.read_body(sname) {
                Some(body) => Ok(truncate_output(body, 16_000)),
                None => bail!("Skill '{sname}' not found in registry."),
            }
        }
        other => bail!("Unknown core tool '{other}'"),
    }
}
