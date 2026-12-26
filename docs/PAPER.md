# Silicon-Aware Harness Engineering: Empirical KV-Cache Physics, BM25 MCP Tool Deferral, and Zero-Stall Context Compaction on 32 GB Apple Silicon

**Author:** Hernán (`herhu`)  
**Date:** December 2026  
**Repository:** [github.com/herhu/harness-compact](https://github.com/herhu/harness-compact)  
**Hardware Substrate:** Apple M5 · 32.0 GB Unified Memory · LM Studio (`llama.cpp` / Metal)  
**Primary Model Evaluated:** `qwen4-35b-a3b-uncensored-heretic-v3` (35B MoE, 3B active, `37.14 GB` weights, `145,920` context)

---

## Abstract

Modern coding-agent harnesses are overwhelmingly designed around cloud-hosted frontier APIs with elastic VRAM fleets and opaque orchestration layers. When deployed on local unified-memory hardware—such as a 32 GB Apple Silicon workstation running 35B MoE weights alongside real-world multi-server Model Context Protocol (MCP) ecosystems—cloud-first assumptions break down catastrophically: minor system-prompt mutations trigger $O(N)$ full-prompt re-prefills over SSD swap, raw MCP catalogs overwhelm local tool selection, and naive chunked summarization stalls sessions for minutes while still dropping critical facts.

Grounded in Barbaste et al.'s July 2026 source-code anatomy of eleven production harnesses (*Harness Engineering*, arXiv:2609.00006v1), we adopt an **empirical-first ("bench before build") methodology** in pure Rust (`rustc 1.92.0`, zero agentic frameworks, zero vector-embedding RAG over code). We construct a five-part ablation suite (`silicon-bench`) and measure every subsystem directly on a 32 GB Apple M5. Our measurements establish four striking hardware-level results:

1. **Bit-perfect KV-prefix freezing yields a 100×–108× warm-turn TTFT speedup (`210.4 s → 2.10 s`, flat $O(1)$ scaling from 4K to 12K tokens)** compared to dynamic-timestamp prefixes (`226.3 s`, 0% reuse), while stripping `<think>` traces from history avoids a **6.7×–10.2× latency tax**.
2. **Collapsing 130 live tools across 9 real MCP servers into a 3-tool SQLite FTS5 BM25 bridge (`Bm25Bridge3`) reduces schema overhead by 98.0% (`16,378 → 322` tokens) and raises tool-selection accuracy from `0.0%` (raw dump) and `37.5%` (static top-8 pre-filter) to `100.0%` (`8/8`).**
3. **A 3-tier hybrid compactor (`HybridThreeTier`) resolves a >200% context overflow (`7,719` tokens vs. `3,859`-token budget) in `1 ms` with `0` LLM calls and `100%` (`8/8`) needle retention**, outperforming chunked LLM summarization (`194.9 s`, `2` LLM calls, `88%` retention) by five orders of magnitude in latency while preserving strictly more facts.
4. **Automated conformance probing eliminates template-level reasoning crashes** (`enable_thinking=false` conflicts), identifying `reasoning_effort="none"` as the only strategy achieving true zero-reasoning auxiliary calls (**13.2× faster**: `1.42 s` vs. `18.8 s`).

We synthesize these empirical winners into **`silicon-harness`**: a ~10 MB RSS Rust harness featuring compile-time context-budget contracts, a Zero-Swap Residency Governor, KV-cached Summarize-by-Append Tier-2 compaction with LSM epoch rollup, a persistent stateful MCP process pool, a non-destructive JSONL Session Tree (`/tree`, `/fork`, `/rewind`), SQLite FTS5 lineage recall, a 60 FPS `ratatui` `/` TUI, `--acp` and OpenAI-compatible `--serve` gateways, and a 3-knob LM Studio Desktop UI plugin bridge with `/rescue` recovery for 100%-wedged chats.

---

## 1. Motivation: The Unified-Memory Cliff

On 32 GB Apple Silicon, CPU, GPU, and KV cache share one physical memory pool. Live hardware telemetry on our test machine (`sysctl hw.memsize`, `sysctl vm.swapusage`, `lms ps`) revealed:

- **Resident weights:** `37.14 GB` on disk (`qwen4-35b-a3b-uncensored-heretic-v3`)
- **Active slots:** `parallel = 4` at `145,920` context tokens
- **macOS swap pressure:** `6,741 MB` used out of `8,192 MB`
- **Cold prefill throughput:** `~71.6 tok/s` under swap pressure

Under these physical constraints, three anti-patterns common in cloud harnesses become fatal locally:
1. **Prefix invalidation:** Any mutation at token $k \approx 0$ forces re-prefill of all $N$ subsequent tokens due to causal self-attention.
2. **Unbounded MCP schema injection:** 9 active local MCP servers (`burp`, `radare2`, `redpent-tools`, `terminal`, `desktop-project-review`, `samsung-tv`, `smartthings`, `stv`, `tv-mcp`) expose **130 tools (~16,378 tokens)**—including **4 colliding tool names** (`list_devices`, `tv_launch`, `tv_power`, `tv_volume`).
3. **Host-runtime & secondary-model overhead:** Heavy JS/Python runtimes and "weak helper model" calls evict resident weights from unified memory, triggering multi-second model swaps.

---

## 2. Design Principles (Grounded in Eleven-Harness Anatomy)

Following the empirical findings of Barbaste et al. (2026):
- **Twin Absences (Observation 9):** Zero agentic orchestration frameworks (hand-rolled `tokio` async middleware loop for byte-level prompt control) and zero vector-embedding RAG over code (in-process `.gitignore`-aware search + SQLite FTS5 BM25 lexical recall at 0 extra VRAM).
- **Rattle-Inspired Contracts in Pure Rust:** While Anthropic's dependently typed Rattle preview currently targets x86-64 Linux only, we enforce its contract discipline via Rust type-state (`TokenBudget`, `FrozenPrefix`, `BoundedPrompt::try_seal` + `emergency_seal`) backed by `proptest` property proofs so over-budget dispatch is structurally impossible.
- **Zero-Swap Residency Governor:** Inspects live `lms ps` and macOS swap telemetry before dispatch and refuses implicit secondary model loads.

---

## 3. Experimental Setup (`silicon-bench`)

All five benchmarks ran consecutively in one zero-crash release execution (`42m 11s`) against the live resident `qwen4-35b-a3b-uncensored-heretic-v3` on Apple M5 32 GB (`results/scorecard.md` & `results/raw.json`).

### 3.1 Conformance & Thinking-Control Matrix (`conformance-bench`)

| Strategy | Status | TTFT (ms) | Total (ms) | Reasoning Chars | Clean `OK` |
| :--- | :--- | ---: | ---: | ---: | :--- |
| `None` (default) | PASS | 17,418 | 18,799 | 39 | true |
| **`ReasoningEffortNone`** | **PASS** | **1,327** | **1,423** | **0** | **true** |
| `ChatTemplateDisableThinking` | PASS | 184 | 1,061 | 39 | true |
| `SoftNoThinkDirective` (`/no_think`) | PASS | 1,484 | 2,841 | 33 | true |

**Finding:** Only `ReasoningEffortNone` achieved true zero-reasoning execution (`0` leaked chars, **13.2× faster** than default) while avoiding Jinja template conflicts. Native tool calling (`true`), zero schema drift (`false`), and Pi's truncation-poisoning guard (`true`) were all verified.

---

### 3.2 KV-Cache & Silicon Physics (`kv-bench`)

We tested three prefix regimes across two context lengths (`4,000` and `12,000` tokens), measuring cold Turn 1 TTFT vs. warm Turn 2 TTFT:

| Condition | Target Tok | T1 TTFT (ms) | T2 TTFT (ms) | T2 Speedup | Prefix Reuse |
| :--- | ---: | ---: | ---: | ---: | ---: |
| **`A_BitPerfectStatic`** | 4,000 | 84,430 | **2,094** | **+97.5%** | **99%** |
| `B_DynamicTimestamp` | 4,000 | 80,664 | 68,891 | +14.6% | 0% |
| `C_UnstrippedThink` (+934 tok) | 4,000 | 63,595 | 14,001 | +78.0% | 80% |
| **`A_BitPerfectStatic`** | 12,000 | 210,424 | **2,099** | **+99.0%** | **100%** |
| `B_DynamicTimestamp` | 12,000 | 223,665 | 226,300 | -1.2% | 0% |
| `C_UnstrippedThink` (+934 tok) | 12,000 | 218,343 | 21,413 | +90.2% | 92% |

**Finding:** `BitPerfectStatic` exhibits **flat $O(1)$ warm TTFT** (`2,094 ms` at 4K → `2,099 ms` at 12K, only `+5 ms` across a 3× context increase). Mutating a single system-prompt timestamp collapses reuse to 0% and causes a **108× slowdown** (`226.3 s` vs. `2.10 s`). Leaving `<think>` traces in history incurs a **6.7×–10.2× latency penalty**.

---

### 3.3 Multi-Server MCP Tool Exposure Scaling (`tool-bench`)

Discovering live tools from `~/.lmstudio/mcp.json` yielded **130 tools across 9/10 live servers** (`~16,378` raw schema tokens) and caught 4 colliding raw tool names (`list_devices`, `tv_launch`, `tv_power`, `tv_volume`), which our gateway canonically namespaced as `{server}__{tool}`.

| Strategy | Schema Tokens | Accuracy (8 tasks) | Avg Turns | Avg Latency (ms) | Malformed JSON |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `A_RawAll(120)` | 14,960 | `0.0%` (0/8) | 1.00 | 0 | 0 |
| **`B_Bm25Bridge3`** | **322** | **`100.0%` (8/8)** | 3.00 | 30,746 | **0** |
| `C_HybridTop8BM25` | 1,122 | `37.5%` (3/8) | 1.00 | 28,427 | 0 |

**Finding:** Injecting all schemas caused complete failure (`0%`). Static prompt-side top-8 BM25 filtering still failed on 62.5% of tasks (`37.5%`). Letting the model drive a 3-tool SQLite FTS5 BM25 bridge (`mcp_search`, `mcp_describe`, `mcp_call`) cut schema tokens by **98.0%** and reached **100.0% accuracy** in nearly identical wall-clock time (`30.7 s` vs. `28.4 s`).

---

### 3.4 Compaction & >200% Overflow Recovery (`compact-bench`)

We replayed a `~7,719`-token reverse-engineering & coding transcript embedded with 8 exact needles (APK path, SHA-256 prefix, internal stream URL, negative file-modification constraint, Frida version, DEX header offset, control port, and bug root cause) plus bulky tool outputs against a strict `3,859`-token usable budget (>200% overflow):

| Strategy | Tokens Before → After | Latency (ms) | LLM Calls | Needle Retention | QA TTFT (ms) | 100% Survival |
| :--- | :--- | ---: | ---: | ---: | ---: | :--- |
| `SoftToolPrune` | 7,719 → 989 | 0 | 0 | **100%** (8/8) | 24,360 | PASS |
| `AnchoredIncremental` | 7,719 → 532 | 136,359 | 1 | **100%** (8/8) | 16,353 | PASS |
| `ChunkedBaseline` | 7,719 → 825 | 194,911 | 2 | 88% (7/8) | 16,161 | PASS |
| `LineageFts` | 7,719 → 564 | 48,094 | 1 | **100%** (8/8) | 18,135 | PASS |
| **`HybridThreeTier`** | **7,719 → 895** | **1** | **0** | **100%** (8/8) | 22,333 | **PASS** |

**Finding:** `HybridThreeTier` resolved a >200% overflow in **1 ms** (`0` LLM calls, **100% retention**), whereas the chunked summarization baseline (`context-compressor` architecture) required **194.9 seconds** across 2 LLM calls and still lost a needle (`88%`). When Tier-2 LLM compaction is eventually required on extreme multi-hour sessions, we further upgrade `LineageFts` with **Summarize-by-Append** (appending the summary request onto the cached prefix rather than starting a cold system prompt) plus LSM-style L1→L2 epoch rollup.

---

### 3.5 File-Editing Dialect Accuracy (`edit-bench`)

| Dialect | 1st-Try Apply Rate | Semantic Pass Rate | Avg Latency (ms) |
| :--- | ---: | ---: | ---: |
| `ExactUnique` | 100% (5/5) | 80% (4/5) | 20,454 |
| **`FuzzyCascade`** | **100% (5/5)** | **80% (4/5)** | 20,454 |
| `UnifiedPatchDsl` | 80% (4/5) | 80% (4/5) | 19,394 |

**Finding:** `FuzzyCascade` matches exact substrings in Stage 1 with zero overhead while providing a 9-stage indentation/whitespace safety net for weaker local quantizations, outperforming unified diff patch syntax by `+20 pts` in 1st-try application.

---

## 4. Resulting Architecture (`silicon-harness`)

Every architectural component in `harness-compact` maps 1:1 to our empirical winners:
- **Core Runtime (`crates/core`):** 3-knob `CompactConfig`, `FrozenPrefix` + `BoundedPrompt` contracts, Zero-Swap Governor, `HybridThreeTier` + KV-cached Summarize-by-Append + SQLite FTS5 LSM `LineageStore`, Pi-style JSONL Session Tree (`/tree`, `/fork`, `/rewind`), `SKILL.md`/`AGENTS.md` progressive disclosure, `FuzzyCascade` editor, immutable 12-pattern Hardline Safety Floor, and LM Studio `.conversation.json` importer/rescuer (`--import-lms`, `/rescue`, `/export`).
- **Stateful MCP Gateway (`crates/mcp-gateway`):** `Bm25Bridge3` backed by `PersistentMcpPool` so stateful analysis servers (`radare2`, `rea`) retain open binary sessions across turns.
- **Interfaces (`crates/tui` + `lmstudio-plugin/`):**
  - 60 FPS `ratatui` TUI with live word-by-word streaming, `/` autocomplete palette, interactive `[y/a/n]` approval modal, and real-time KV/RAM/Swap HUD.
  - `--acp` stdio JSON-RPC Agent Client Protocol server.
  - `--serve` OpenAI-compatible HTTP gateway (`/v1/chat/completions`, `/v1/compact`).
  - Ultra-thin 3-knob LM Studio Desktop UI plugin (`lmstudio-plugin/`) calling `silicon-harness --compact-stdin` directly, fixing SDK invalid-tool-request and Jinja thinking crashes, and exposing `/compact`, `/status`, and `/rescue` inside LM Studio Desktop.

---

## 5. References

1. P. Barbaste, T. Darrigol, G. Vu, and T. Wiltberger. *Harness Engineering: Anatomy, Architecture, and Evolution of Coding Agents — A Source-Code Study of Eleven Systems*. arXiv:2609.00006v1, July 2026.
2. X. Lin et al. *Agentic Harness Engineering: Observability-driven Automatic Evolution of Coding-Agent Harnesses*. arXiv:2604.25850, April 2026.
3. P. Rajasekaran et al. *Effective Context Engineering for AI Agents*. Anthropic Engineering Blog, September 2025.
4. L. Schoch. *opencode-cache-compact: Cache-Friendly Context Compaction for Local LLMs*. GitHub, 2026.
5. Anthropic. *Rattle: Dependently Typed Systems Language & AnTT Proof Assistant (Research Preview)*. GitHub (`anthropics/rattle`), December 2026.
