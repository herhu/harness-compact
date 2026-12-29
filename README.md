# harness-compact (`silicon-harness`)

> **Moved to the unified monorepo:** The Rust engine now lives directly inside **[`herhu/silicon-harness/rust`](https://github.com/herhu/silicon-harness/tree/main/rust)** alongside the LM Studio plugin (`src/`), macOS **Colo** Dynamic Island HUD (`macos/Colo/`), and SHA-256 verified **prebuilt release binaries** (zero Cargo required). Follow development and releases at **[`herhu/silicon-harness`](https://github.com/herhu/silicon-harness)**. This repository is kept for benchmark paper history (`docs/PAPER.md`, `results/scorecard.md`).

A **pure-Rust, KV-cache-native, Rattle-contract-inspired** local AI agent harness, empirical benchmark suite, persistent Tokio daemon (`--daemon`), and **MCP stdio server (`--mcp`)** powering both **LM Studio Desktop** ([`hernanhumana/silicon-harness`](https://github.com/herhu/silicon-harness)) and **LM Studio Bionic** on Apple Silicon.

> **Read the Technical Paper:** [`docs/PAPER.md`](docs/PAPER.md) — *Silicon-Aware Harness Engineering: Empirical KV-Cache Physics, BM25 MCP Tool Deferral, and Zero-Stall Context Compaction on 32 GB Apple Silicon*  
> **Raw Benchmark Scorecard:** [`results/scorecard.md`](results/scorecard.md)

---

## Empirical Benchmark Winners (Apple M5 32 GB · `qwen4-35b-a3b-uncensored-heretic-v3`)

| Subsystem | Empirical Winner | Baseline / Loser | Measured Advantage |
| :--- | :--- | :--- | :--- |
| **Safe `no_think` Flag** | `ReasoningEffortNone` (`1.42s`, `0` reasoning chars) | Default (`18.8s`, `39c`); `enable_thinking=false` (`39c` leaked) | **13.2× faster**, zero Jinja 500s |
| **Local KV-Cache Prefix** | `BitPerfectStatic` (12K: `210.4s → 2.10s`, `100%` hit) | `DynamicTimestamp` (`226.3s`, `0%` hit); `UnstrippedThink` (`21.4s`) | **100×–108× faster** warm TTFT ($O(1)$ vs $O(N)$) |
| **10-MCP Tool Exposure** *(130 live tools, 4 collisions caught)* | `Bm25Bridge3` (`322` tok, **`100%` `8/8`**) | `RawAll` (`14,960` tok, `0%`); `HybridTop8BM25` (`37.5%`) | **98.0% fewer tokens**, **+62.5 to +100 pts accuracy** |
| **Context Compaction** *(>200% overflow)* | `HybridThreeTier` + `LineageFts` (`1 ms`, `0` LLM calls, **`100%` `8/8`**) | `ChunkedBaseline` (`194.9s`, `2` LLM calls, `88%` `7/8`) | **~195,000× faster** on Tier-1, **higher retention** |
| **File Editing Dialect** | `FuzzyCascade` (`100%` `5/5` 1st-try apply, `80%` pass) | `UnifiedPatchDsl` (`80%` `4/5` apply) | **+20 pts** 1st-try apply rate |

---

## Workspace Layout

- `crates/core` — Rattle-style compile-time budget contracts (`TokenBudget`, `FrozenPrefix`, `BoundedPrompt`), Apple Silicon Zero-Swap Residency Governor, bit-perfect KV normalizer & auditor, live SSE streaming + Pi truncation guard + Hermes schema coercion, `HybridThreeTier` + KV-cached **Summarize-by-Append** + SQLite FTS5 LSM `LineageStore`, Pi-style JSONL Session Tree (`/tree`, `/fork`, `/rewind`), `agentskills.io` `SKILL.md` + `AGENTS.md` progressive disclosure, `FuzzyCascade` editor, immutable 12-pattern Hardline Safety Floor, and LM Studio `.conversation.json` importer/rescuer (`--import-lms`, `/rescue`, `/export`).
- `crates/mcp-gateway` — Concurrent stdio MCP discoverer, collision-free `{server}__{tool}` namespacing, SQLite FTS5 `Bm25Bridge3` (`mcp_search` / `mcp_describe` / `mcp_call`), and **`PersistentMcpPool`** (keeps stateful servers like `radare2`/`rea` hot across calls).
- `crates/tui` — Multi-mode `silicon-harness` binary (`v4.3.0`):
  - **60 FPS `ratatui` TUI** with live word-by-word streaming, `/` autocomplete palette, interactive `[y/a/n]` approval modal, and real-time Silicon KV/RAM/Swap HUD.
  - **`--daemon`** — persistent Tokio `kqueue` NDJSON daemon (`op: "compact"`, parallel tool execution, Hippocampal SQLite FTS5 Sleep Memory) powering the **`hernanhumana/silicon-harness`** LM Studio Desktop plugin.
  - **`--mcp [--memory-only]`** — zero-overhead standard MCP stdio JSON-RPC 2.0 server. Use **`--mcp --memory-only`** with **LM Studio Bionic** (5 zero-overlap companion tools: `sh_memory_recall`, `sh_memory_record`, `sh_memory_list`, `sh_memory_sleep`, `sh_plan_save` — won't duplicate Bionic's built-in shell/file tools!), or plain `--mcp` for bare MCP clients (all 10 tools, 16 KB output cap). Emits telemetry strictly to `~/.silicon-harness/live-hud-bionic.json`.
  - **`--sync-bionic-sleep`** — pure-Rust read-only ingester that copies completed Bionic `ng-sessions.sqlite` turns (cursor-tracked) into the shared SQLite episodic buffer (`0` GPU VRAM) so `@sleep` consolidates them cleanly.
  - **`--import-lms <chat.conversation.json>`** — rescues 100%-stuck LM Studio chats directly.
  - **`--acp`** — Agent Client Protocol stdio JSON-RPC server (Zed / JetBrains / meta-harnesses).
  - **`--serve 127.0.0.1:8787`** — OpenAI-compatible HTTP gateway (`/v1/chat/completions`, `/v1/compact`).
  - **`--compact-stdin`** — one-shot JSON compaction bridge.
- `crates/bench` — 5-part empirical ablation & conformance suite (`silicon-bench`).
- `docs/PAPER.md` — Full engineering paper with empirical tables and methodology.

---

## Quick Start

### 1. Build & Verify (42 Tests + Strict Clippy)
```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --bin silicon-harness
```

### 2. Power LM Studio Desktop (`hernanhumana/silicon-harness`)
Once built at `~/projects/harness-compact/target/release/silicon-harness`, the **`hernanhumana/silicon-harness`** LM Studio plugin auto-discovers it automatically (or set `SILICON_HARNESS_BIN=/path/to/silicon-harness`).

### 3. Power LM Studio Bionic / Any MCP Client (`--mcp`)
Add `./target/release/silicon-harness` with args `--mcp --memory-only` inside **Bionic → Settings → MCP → `+ Add custom MCP`** (recommended: 3 shared memory tools, zero overlap with Bionic's built-in harness). Run `bash ~/projects/silicon-harness/scripts/install-bionic-mcp.sh` to install the companion Agent Skill (`~/.agents/skills/silicon-harness/SKILL.md`) and clean up any legacy plugin folder. Both LM Studio Desktop and Bionic share `~/.silicon-harness/memory.sqlite` (SQLite WAL) while isolating HUD files (`live-hud.json` vs `live-hud-bionic.json`).

### 3. Launch the 60 FPS Standalone Rust TUI (or Rescue a 100%-Stuck Chat)
```bash
lms server start
LM_API_TOKEN="<your-token>" ./target/release/silicon-harness

# Or import & rescue a stuck LM Studio conversation immediately:
LM_API_TOKEN="<your-token>" ./target/release/silicon-harness \
  --import-lms ~/.lmstudio/conversations/<id>.conversation.json
```

### 4. Platform Modes (`--acp` & `--serve`)
```bash
# Agent Client Protocol (Zed / IDE / Meta-Harness)
LM_API_TOKEN="<your-token>" ./target/release/silicon-harness --acp

# OpenAI-Compatible "Agent-as-a-Model" HTTP Gateway
LM_API_TOKEN="<your-token>" ./target/release/silicon-harness --serve 127.0.0.1:8787
```

### 5. Re-Run Phase 0 Benchmarks on Any Local Model
```bash
LM_API_TOKEN="<your-token>" ./target/release/silicon-bench all
```
