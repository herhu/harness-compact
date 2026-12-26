# harness-compact (`silicon-harness`)

A **pure-Rust, KV-cache-native, Rattle-contract-inspired** local AI agent harness and empirical benchmark suite engineered specifically for **Apple Silicon 32 GB Unified Memory + LM Studio**.

Built from first principles (zero agentic frameworks, zero vector-embedding RAG over code) and validated empirically on real hardware before locking in defaults.

---

## Empirical Benchmark Winners (Apple M5 32 GB · `qwen4-35b-a3b-uncensored-heretic-v3`)

Full raw report: [`results/scorecard.md`](results/scorecard.md)

| Subsystem | Empirical Winner | Baseline / Loser | Measured Advantage |
| :--- | :--- | :--- | :--- |
| **Safe `no_think` Flag** | `ReasoningEffortNone` (`1.42s`, `0` reasoning chars) | Default (`18.8s`, `39c`); `enable_thinking=false` (`39c` leaked) | **13.2× faster**, zero Jinja 500s |
| **Local KV-Cache Prefix** | `BitPerfectStatic` (12K: `210.4s → 2.10s`, `100%` hit) | `DynamicTimestamp` (`226.3s`, `0%` hit); `UnstrippedThink` (`21.4s`) | **100×–108× faster** warm TTFT ($O(1)$ vs $O(N)$) |
| **10-MCP Tool Exposure** *(130 live tools, 4 collisions caught)* | `Bm25Bridge3` (`322` tok, **`100%` `8/8`**) | `RawAll` (`14,960` tok, `0%`); `HybridTop8BM25` (`37.5%`) | **98.0% fewer tokens**, **+62.5 to +100 pts accuracy** |
| **Context Compaction** *(>200% overflow)* | `HybridThreeTier` + `LineageFts` (`1 ms`, `0` LLM calls, **`100%` `8/8`**) | `ChunkedBaseline` (`194.9s`, `2` LLM calls, `88%` `7/8`) | **~195,000× faster** on Tier-1, **higher retention** |
| **File Editing Dialect** | `FuzzyCascade` (`100%` `5/5` 1st-try apply, `80%` pass) | `UnifiedPatchDsl` (`80%` `4/5` apply) | **+20 pts** 1st-try apply rate |

---

## Architecture (`Cargo` Workspace)

- `crates/core` — Rattle-style compile-time budget contracts (`TokenBudget`, `FrozenPrefix`, `BoundedPrompt`), Apple Silicon Zero-Swap Residency Governor, bit-perfect KV normalizer & auditor, LM Studio SSE client with Pi truncation guard + Hermes schema coercion, 3-tier `HybridThreeTier` + SQLite FTS5 `LineageStore`, Pi-style JSONL Session Tree (`/tree`, `/fork`, `/rewind`), `agentskills.io` `SKILL.md` + `AGENTS.md` auto-discovery, in-process `.gitignore`-aware search, `FuzzyCascade` editor, and immutable 12-pattern Hardline Safety Floor.
- `crates/mcp-gateway` — Concurrent stdio MCP JSON-RPC client for `~/.lmstudio/mcp.json`, automatic duplicate-tool namespacing, and SQLite FTS5 BM25 3-tool bridge (`mcp_search` / `mcp_describe` / `mcp_call`).
- `crates/tui` — 60 FPS `ratatui` terminal harness (`silicon-harness`) with live `/` autocomplete palette and real-time Silicon KV/RAM/Swap HUD.
- `crates/bench` — 5-part empirical ablation & conformance benchmark suite (`silicon-bench`).

---

## Quick Start

### 1. Build & Test
```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --workspace
```

### 2. Launch the Interactive `/` TUI Harness
```bash
lms server start
LM_API_TOKEN="<your-token>" ./target/release/silicon-harness
```
Inside the TUI, type `/` to open the live autocomplete palette:
- `/compact` (or `/compact --deep` for Tier-2 SQLite FTS5 Lineage summary)
- `/status` · `/kv` · `/tree` · `/fork <id>` · `/rewind [N]` · `/mcp` · `/skills` · `/mode <plan|default|yolo>` · `/clear`

### 3. Re-Run Empirical Benchmarks on Any Local Model
```bash
LM_API_TOKEN="<your-token>" ./target/release/silicon-bench all
```
