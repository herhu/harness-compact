import { createConfigSchematics } from "@lmstudio/sdk";

/**
 * Only 3 core compaction knobs (replacing 17 interdependent settings).
 */
export const configSchematics = createConfigSchematics()
  .field(
    "autoCompact",
    "boolean",
    {
      displayName: "Auto-compact (HybridThreeTier)",
      subtitle:
        "Automatically run 1ms Tier-1 tool-output pruning & KV-safe compaction when context crosses threshold (uses Rust silicon-harness if installed, pure-TS fallback otherwise).",
    },
    true,
  )
  .field(
    "triggerPercent",
    "numeric",
    {
      displayName: "Trigger threshold (% of context)",
      subtitle: "Compact when estimated prompt tokens cross this share of the model window.",
      min: 40,
      max: 92,
      int: true,
      slider: { step: 5, min: 40, max: 92 },
    },
    75,
  )
  .field(
    "keepRecentTokens",
    "numeric",
    {
      displayName: "Keep recent verbatim (tokens)",
      subtitle: "Most recent turns preserved untouched at full fidelity.",
      min: 512,
      max: 32000,
      int: true,
    },
    6000,
  )
  .build();
