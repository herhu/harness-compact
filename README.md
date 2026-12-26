# harness-compact (Silicon Harness)

A pure-Rust, KV-cache-native, Rattle-contract-inspired local AI agent harness and empirical benchmark suite engineered for **Apple Silicon 32 GB Unified Memory + LM Studio**.

## Architecture Principles
- **Measure first (`silicon-bench`):** Empirically ablate KV-cache prefix normalization, MCP tool exposure, context compaction, file-edit dialects, and local-model quirks on real hardware before locking in defaults.
- **Zero frameworks, zero code RAG:** Hand-rolled `tokio` async middleware loop + in-process lexical search (SQLite FTS5/BM25).
- **Zero-Swap Residency Governor:** Respects unified memory limits on 32 GB Macs—never silently evicts resident weights.
- **Rattle-inspired contracts in Rust:** Type-state bounded prompts (`BoundedPrompt`, `FrozenPrefix`) and `proptest` invariants so 100%-context crashes are structurally impossible.

## Quick Start (Phase 0 Benchmarks)
```bash
lms server start
cargo test --workspace
cargo run --release -p silicon-bench -- all
```
