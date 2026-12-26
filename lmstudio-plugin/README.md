# Silicon Compact (`hernanhumana/silicon-compact`)

A **3-knob, KV-cache-friendly, engine-verified** context compactor & `/rescue` plugin for LM Studio Desktop.

Built from empirical ablation benchmarks on Apple Silicon (`harness-compact`), Silicon Compact solves three common pain points in LM Studio plugins:

1. **Zero over-configuration** — Only **3 knobs** (`Auto-compact`, `Trigger threshold %`, `Keep recent verbatim tokens`) instead of 15+ interdependent settings.
2. **Engine-verified context meter (no black box)** — Uses the loaded model's own tokenizer (`countTokens`) and `llama.cpp`'s returned `stats.promptTokensCount` + `f_keep` KV-cache reuse % so you can see and independently verify the exact tokens the model evaluated (and cross-check against `lms log stream`).
3. **`/rescue` for 100%-stuck chats** — LM Studio's SDK isolates plugins from mutating the active chat's bottom-right context ring. Typing `/rescue` creates a fresh low-context `.conversation.json` in `~/.lmstudio/conversations/` with your model and plugins preserved, resetting the UI ring in a new session.

---

## Slash Commands (Type directly in LM Studio Chat)

| Command | Speed | What it does |
| :--- | :--- | :--- |
| `/status` | Instant | Shows exact model-tokenizer count, context %, engine mode (`rust` or `ts-fallback`), and active knobs. |
| `/compact` | ~1–150 ms (`0` LLM calls) | Strips `<think>` history bloat, prunes oversized old tool outputs outside your recent tail, and preserves KV-cache prefix stability. |
| `/compact --deep` | 1 native LLM call | Collapses older turns into a structured technical handoff (`Objective`, `Constraints`, `Verified Facts`, `Work State & Next Move`) while keeping your recent tail verbatim. |
| `/rescue` | ~1–150 ms (`0` LLM calls) | Runs `/compact` **and** writes a fresh `.conversation.json` in LM Studio's left sidebar to reset a 100%-full UI context ring in a new session. |
| `/rescue --deep` | 1 native LLM call | Runs `/compact --deep` and writes a clean ~5–15% ring `.conversation.json` in a new session. |

---

## Live Engine-Verified HUD

On every turn, Silicon Compact displays:
- **Live prefill progress bar** with `tok/s`, `llama.cpp` `KV reuse %`, and `ETA`.
- **Engine-verified completion receipt** comparing full transcript tokens vs. `llama.cpp`'s actual `promptTokensCount`.
- **Honest UI-ring drift notice** whenever LM Studio's bottom-right ring (which counts the full visible transcript) diverges from what the model actually received, reminding you that `/rescue` resets the ring in a new session.

---

## Zero-Dependency Install + Optional Pure Rust Acceleration

- **Out of the box (1-click Hub install):** Works immediately on macOS, Windows, and Linux using the built-in zero-dependency TypeScript `HybridThreeTier` engine.
- **Optional Pure Rust turbo mode:** If you build [`harness-compact`](https://github.com/herhu/harness-compact) locally (`cargo build --release --workspace`) or set `SILICON_HARNESS_BIN=/path/to/silicon-harness`, the plugin automatically upgrades to the Pure Rust engine with SQLite FTS5 verbatim lineage archiving (`~/.harness-compact/lineage.sqlite`).

---

## Source Code & Benchmarks

Full open-source repository, 5-part empirical ablation benchmark suite, and technical paper:
[https://github.com/herhu/harness-compact](https://github.com/herhu/harness-compact)
