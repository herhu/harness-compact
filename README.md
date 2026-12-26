# harness-compact (`silicon-harness`)

A **pure-Rust, KV-cache-native, Rattle-contract-inspired** local AI agent harness, empirical benchmark suite, and 3-knob LM Studio Desktop UI plugin engineered specifically for **Apple Silicon 32 GB Unified Memory + LM Studio**.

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
- `crates/tui` — Multi-mode `silicon-harness` binary:
  - **60 FPS `ratatui` TUI** with live word-by-word streaming, `/` autocomplete palette, interactive `[y/a/n]` approval modal, and real-time Silicon KV/RAM/Swap HUD.
  - **`--import-lms <chat.conversation.json>`** — rescues 100%-stuck LM Studio chats directly.
  - **`--acp`** — Agent Client Protocol stdio JSON-RPC server (Zed / JetBrains / meta-harnesses).
  - **`--serve 127.0.0.1:8787`** — OpenAI-compatible HTTP gateway (`/v1/chat/completions`, `/v1/compact`).
  - **`--compact-stdin`** — sub-millisecond JSON compaction bridge powering the LM Studio Desktop UI plugin.
- `crates/bench` — 5-part empirical ablation & conformance suite (`silicon-bench`).
- `lmstudio-plugin/` — Ultra-thin, **3-knob, crash-free LM Studio Desktop UI plugin** (`herhu/silicon-compact`) backed by the compiled Rust binary, supporting `/compact`, `/compact --deep`, `/rescue`, and `/status` right inside LM Studio Desktop!
- `docs/PAPER.md` — Full engineering paper with empirical tables and methodology.

---

## Quick Start

### 1. Build & Verify (18 Tests + Strict Clippy)
```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --workspace
```

### 2. Use Directly Inside LM Studio Desktop UI (`lmstudio-plugin/`)
```bash
cd lmstudio-plugin
npm install
lms dev
```
Then enable **`herhu/silicon-compact`** in LM Studio's Plugins sidebar (only 3 knobs: `Auto-compact`, `Trigger %`, `Keep recent tokens`). Inside any LM Studio chat—even one stuck at `100.0%`—type:
- `/compact` (instant 1 ms Tier-1 tool-output prune)
- `/compact --deep` (KV-cached Summarize-by-Append)
- `/rescue` (writes a brand-new ~5% context-ring continuation chat right into `~/.lmstudio/conversations/`!)
- `/status`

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
