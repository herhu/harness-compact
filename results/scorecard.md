# Silicon Harness Phase 0 Empirical Scorecard

- **Generated:** `2026-12-25T23:20:31.374992+00:00`
- **Hardware:** `Apple M5` (32.0 GB Unified Memory)
- **Resident Model:** `qwen4-35b-a3b-uncensored-heretic-v3`
- **macOS Swap at Start:** 6740.9 MB used / 8192.0 MB total

### Hardware Advisories
- Model 'qwen4-35b-a3b-uncensored-heretic-v3' has parallel=4 slots on 32 GB unified memory — lowering to parallel=1 reduces KV-cache RAM by ~4x.
- Model 'qwen4-35b-a3b-uncensored-heretic-v3' weight size (37.14 GB) is near/above 32 GB unified memory — Zero-Swap Governor will forbid secondary model loads.
- macOS swap currently at 6741 MB used — watch for prompt prefill latency spikes.

## 1. Conformance & Quirk Matrix

- **Winning Safe `no_think` Strategy:** `ReasoningEffortNone`
- **Native Tool Calling:** `true` | **Schema Drift Observed:** `false` | **Truncation Guard Verified:** `true`

| Strategy | Status | TTFT (ms) | Total (ms) | Reasoning Chars | Clean OK |
| :--- | :--- | ---: | ---: | ---: | :--- |
| `None` | PASS | 17418 | 18799 | 39 | true |
| `ReasoningEffortNone` | PASS | 1327 | 1423 | 0 | true |
| `ChatTemplateDisableThinking` | PASS | 184 | 1061 | 39 | true |
| `SoftNoThinkDirective` | PASS | 1484 | 2841 | 33 | true |

## 2. KV-Cache & Silicon Physics (`kv-bench`)

| Condition | Target Tok | T1 TTFT (ms) | T2 TTFT (ms) | T2 Speedup | Prefix Reuse | Swap Δ (MB) |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| `A_BitPerfectStatic` | 4000 | 84430 | 2094 | +97.5% | 99% | +2076.6 |
| `B_DynamicTimestamp` | 4000 | 80664 | 68891 | +14.6% | 0% | +698.6 |
| `C_UnstrippedThink` | 4000 | 63595 | 14001 | +78.0% | 80% | +606.2 |
| `A_BitPerfectStatic` | 12000 | 210424 | 2099 | +99.0% | 100% | -79.9 |
| `B_DynamicTimestamp` | 12000 | 223665 | 226300 | -1.2% | 0% | -3571.6 |
| `C_UnstrippedThink` | 12000 | 218343 | 21413 | +90.2% | 92% | +320.9 |

## 3. 10-MCP Tool Exposure Scaling (`tool-bench`)

- **Live Servers:** 9/10 (`burp, desktop-project-review, radare2, redpent-tools, samsung-tv, smartthings, stv, terminal, tv-mcp`)
- **Discovered Tools:** 130 (duplicates safely namespaced: `["list_devices", "tv_launch", "tv_power", "tv_volume"]`)
- **Schema Overhead:** RawAll `~16378` tok vs BM25 Bridge `~322` tok

| Strategy | Schema Tokens | Accuracy | Avg Turns | Avg Latency (ms) | Malformed JSON |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `A_RawAll(120)` | 14960 | 0.0% (0/8) | 1.00 | 0 | 0 |
| `B_Bm25Bridge3` | 322 | 100.0% (8/8) | 3.00 | 30746 | 0 |
| `C_HybridTop8BM25` | 1122 | 37.5% (3/8) | 1.00 | 28427 | 0 |

## 4. Compaction & 100% Overflow Recovery (`compact-bench`)

- **Transcript:** `~7719` tokens vs **Budget:** `3859` tokens (>200% overflow stress test)

| Strategy | Tokens Before → After | Latency (ms) | LLM Calls | Needle Retention | QA TTFT (ms) | 100% Survival | Tier-3 Rescue |
| :--- | :--- | ---: | ---: | ---: | ---: | :--- | :--- |
| `SoftToolPrune` | 7719 → 989 | 0 | 0 | **100%** (8/8) | 24360 | PASS | false |
| `AnchoredIncremental` | 7719 → 532 | 136359 | 1 | **100%** (8/8) | 16353 | PASS | false |
| `ChunkedBaseline` | 7719 → 825 | 194911 | 2 | **88%** (7/8) | 16161 | PASS | false |
| `LineageFts` | 7719 → 564 | 48094 | 1 | **100%** (8/8) | 18135 | PASS | false |
| `HybridThreeTier` | 7719 → 895 | 1 | 0 | **100%** (8/8) | 22333 | PASS | false |

## 5. File Edit Dialect Accuracy (`edit-bench`)

| Dialect | 1st-Try Apply Rate | Semantic Pass Rate | Avg Latency (ms) |
| :--- | ---: | ---: | ---: |
| `ExactUnique` | 100% (5/5) | **80%** (4/5) | 20454 |
| `FuzzyCascade` | 100% (5/5) | **80%** (4/5) | 20454 |
| `UnifiedPatchDsl` | 80% (4/5) | **80%** (4/5) | 19394 |
