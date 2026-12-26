import { spawn } from "node:child_process";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import {
  Chat,
  type LLM,
  type PredictionLoopHandlerController,
  type Tool,
} from "@lmstudio/sdk";
import { configSchematics } from "./config";

interface WireMessage {
  role: "system" | "user" | "assistant" | "tool";
  content: string;
  name?: string;
  tool_call_id?: string;
}

interface RustCompactResponse {
  compacted: boolean;
  messages: WireMessage[];
  tokens_before: number;
  tokens_after: number;
  report?: {
    strategy: string;
    latency_ms: number;
    llm_calls: number;
    used_emergency_rescue: boolean;
  };
  rescued_conversation_path?: string;
}

const RUST_BIN =
  process.env.SILICON_HARNESS_BIN ??
  path.join(
    os.homedir(),
    "projects",
    "harness-compact",
    "target",
    "release",
    "silicon-harness",
  );

function callRustCompactBridge(payload: Record<string, unknown>): Promise<RustCompactResponse> {
  return new Promise((resolve, reject) => {
    const child = spawn(RUST_BIN, ["--compact-stdin"], {
      stdio: ["pipe", "pipe", "pipe"],
      env: process.env,
    });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (d) => {
      stdout += d.toString();
    });
    child.stderr.on("data", (d) => {
      stderr += d.toString();
    });
    child.on("error", (err) => reject(err));
    child.on("close", (code) => {
      if (code !== 0) {
        reject(new Error(`silicon-harness --compact-stdin exited ${code}: ${stderr.trim()}`));
        return;
      }
      try {
        resolve(JSON.parse(stdout.trim()) as RustCompactResponse);
      } catch (e) {
        reject(new Error(`Invalid JSON from Rust bridge: ${String(e)}`));
      }
    });
    child.stdin.write(JSON.stringify(payload));
    child.stdin.end();
  });
}

function toWireMessages(history: Chat): WireMessage[] {
  const out: WireMessage[] = [];
  for (const msg of history.getMessagesArray()) {
    const role = msg.getRole();
    const text = (msg.getText() ?? "").trim();

    const toolReqs = msg.getToolCallRequests();
    const toolRes = msg.getToolCallResults();

    if (role === "tool" || toolRes.length > 0) {
      if (toolRes.length > 0) {
        for (const r of toolRes) {
          const content =
            typeof r.content === "string" ? r.content : JSON.stringify(r.content ?? "");
          if (content.trim()) {
            out.push({
              role: "tool",
              name: "mcp_tool",
              tool_call_id: r.toolCallId,
              content,
            });
          }
        }
      } else if (text) {
        out.push({ role: "tool", name: "mcp_tool", content: text });
      }
      continue;
    }

    if (role === "assistant" && toolReqs.length > 0) {
      const reqSummary = toolReqs
        .map((r) => `[tool_call ${r.name}(${JSON.stringify(r.arguments ?? {})})]`)
        .join("\n");
      const combined = text ? `${text}\n${reqSummary}` : reqSummary;
      out.push({ role: "assistant", content: combined });
      continue;
    }

    if (!text) continue;
    if (role === "system" || role === "user" || role === "assistant") {
      out.push({ role, content: text });
    }
  }
  return out;
}

function buildChatFromWire(messages: WireMessage[]): Chat {
  const chat = Chat.empty();
  for (const m of messages) {
    const role = m.role === "tool" ? "user" : m.role;
    const content = m.role === "tool" ? `[Tool ${m.name ?? "output"}]\n${m.content}` : m.content;
    chat.append(role, content);
  }
  return chat;
}

function renderBar(ratio: number, width = 10): string {
  const clamped = Math.max(0, Math.min(1, ratio));
  const filled = Math.round(clamped * width);
  return `[${"█".repeat(filled)}${"░".repeat(width - filled)}]`;
}

function formatEta(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) return "<1s";
  const s = Math.round(seconds);
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  const rem = s % 60;
  return `${m}m ${rem}s`;
}

interface LiveSlotTelemetry {
  kvKeepPct?: number;
  tokPerSec?: number;
}

/** Reads the last ~8 KB of today's LM Studio server log to surface real llama.cpp KV reuse (f_keep) & tok/s. */
function readLiveSlotTelemetry(sinceOffset: number): LiveSlotTelemetry {
  try {
    const now = new Date();
    const yyyy = now.getFullYear();
    const mm = String(now.getMonth() + 1).padStart(2, "0");
    const dd = String(now.getDate()).padStart(2, "0");
    const logDir = path.join(os.homedir(), ".lmstudio", "server-logs", `${yyyy}-${mm}`);
    const logFile = path.join(logDir, `${yyyy}-${mm}-${dd}.1.log`);
    if (!fs.existsSync(logFile)) return {};
    const stat = fs.statSync(logFile);
    const start = Math.max(sinceOffset, stat.size - 8192);
    const len = Math.max(0, stat.size - start);
    if (len === 0) return {};
    const fd = fs.openSync(logFile, "r");
    try {
      const buf = Buffer.alloc(len);
      fs.readSync(fd, buf, 0, len, start);
      const chunk = buf.toString("utf8");
      const out: LiveSlotTelemetry = {};
      const keepMatches = [...chunk.matchAll(/f_keep\s*=\s*([0-9.]+)/g)];
      if (keepMatches.length > 0) {
        const lastKeep = Number.parseFloat(keepMatches[keepMatches.length - 1][1]);
        if (Number.isFinite(lastKeep)) out.kvKeepPct = Math.round(lastKeep * 100);
      }
      const speedMatches = [...chunk.matchAll(/\/\s*([0-9.]+)\s+tokens per second/g)];
      if (speedMatches.length > 0) {
        const lastSpeed = Number.parseFloat(speedMatches[speedMatches.length - 1][1]);
        if (Number.isFinite(lastSpeed)) out.tokPerSec = Math.round(lastSpeed);
      }
      return out;
    } finally {
      fs.closeSync(fd);
    }
  } catch {
    return {};
  }
}

function currentLogByteOffset(): number {
  try {
    const now = new Date();
    const yyyy = now.getFullYear();
    const mm = String(now.getMonth() + 1).padStart(2, "0");
    const dd = String(now.getDate()).padStart(2, "0");
    const logFile = path.join(
      os.homedir(),
      ".lmstudio",
      "server-logs",
      `${yyyy}-${mm}`,
      `${yyyy}-${mm}-${dd}.1.log`,
    );
    return fs.existsSync(logFile) ? fs.statSync(logFile).size : 0;
  } catch {
    return 0;
  }
}

function isRealModel(source: unknown): source is LLM {
  return (
    typeof source === "object" &&
    source !== null &&
    "getContextLength" in source &&
    "act" in source
  );
}

export async function predictionLoopHandler(
  ctl: PredictionLoopHandlerController,
): Promise<void> {
  try {
    await runHandler(ctl);
  } catch (error) {
    if (ctl.abortSignal.aborted) return;
    try {
      const block = ctl.createContentBlock({
        includeInContext: false,
        style: { type: "customLabel", label: "silicon-compact" },
      });
      const msg = error instanceof Error ? error.message : String(error);
      block.appendText(`silicon-compact error: ${msg.split(/\r?\n/)[0].slice(0, 300)}`);
    } catch {
      // Controller already closed
    }
  }
}

async function runHandler(ctl: PredictionLoopHandlerController): Promise<void> {
  const cfg = ctl.getPluginConfig(configSchematics);
  const source = await ctl.tokenSource();
  const history = await ctl.pullHistory();
  const wireMessages = toWireMessages(history);

  let contextLength = 32768;
  let modelId = "";
  if (isRealModel(source)) {
    modelId = source.identifier ?? "";
    try {
      const len = await source.getContextLength();
      if (len > 0) contextLength = len;
    } catch {
      // Fallback to 32768
    }
  }

  // Detect slash commands typed directly inside LM Studio Chat UI!
  const lastMsg = wireMessages[wireMessages.length - 1];
  const lastText = lastMsg?.role === "user" ? lastMsg.content.trim() : "";
  const isSlash = lastText.startsWith("/");

  if (isSlash) {
    const parts = lastText.split(/\s+/);
    const cmd = parts[0].toLowerCase();
    const priorMessages = wireMessages.slice(0, -1);

    if (cmd === "/status" || cmd === "/usage") {
      const resp = await callRustCompactBridge({
        messages: priorMessages,
        context_length: contextLength,
        auto_compact: false,
        trigger_percent: cfg.get("triggerPercent"),
        keep_recent_tokens: cfg.get("keepRecentTokens"),
        force: false,
        model: modelId,
      });
      const pct = Math.round((resp.tokens_after / contextLength) * 100);
      const block = ctl.createContentBlock({
        includeInContext: false,
        style: { type: "customLabel", label: "silicon-compact" },
      });
      block.appendText(
        `Silicon Compact Status:\n` +
          `• Model: ${modelId || "unknown"} (context: ${contextLength.toLocaleString()} tok)\n` +
          `• Normalized prompt (after <think> strip): ~${resp.tokens_after.toLocaleString()} tok (${pct}%)\n` +
          `• Knobs: auto=${cfg.get("autoCompact")} | trigger=${cfg.get("triggerPercent")}% | keep_recent=${cfg.get("keepRecentTokens")} tok\n` +
          `• Commands: /compact, /compact --deep, /rescue (spawns fresh ~5% ring chat in LM Studio!), /status`,
      );
      return;
    }

    if (cmd === "/compact" || cmd === "/compress" || cmd === "/rescue") {
      const forceDeep = parts.includes("--deep");
      const isRescue = cmd === "/rescue";
      const status = ctl.createStatus({
        status: "loading",
        text: forceDeep
          ? "Running native SDK deep summary (collapsing to ~6K tok)..."
          : isRescue
            ? "Rust engine rescuing chat into fresh LM Studio conversation..."
            : "Running Rust HybridThreeTier compaction...",
      });

      let prebuiltSummary: string | undefined;
      if (forceDeep && isRealModel(source)) {
        // First run instant Tier-1 prune in Rust so the summarizer prompt is small & fast,
        // then summarize natively via LM Studio SDK (zero HTTP API token needed!).
        const prePrune = await callRustCompactBridge({
          messages: priorMessages,
          context_length: contextLength,
          auto_compact: true,
          trigger_percent: cfg.get("triggerPercent"),
          keep_recent_tokens: cfg.get("keepRecentTokens"),
          force: true,
          force_deep: false,
          model: modelId,
        });
        const sumChat = buildChatFromWire(prePrune.messages);
        sumChat.append(
          "user",
          "[COMPACTION REQUEST — DO NOT CALL TOOLS]\n" +
            "Produce ONE concise technical handoff summarizing everything accomplished so far so we can reset the context window cleanly.\n" +
            "Preserve ALL exact file paths, URLs, SHA-256 hashes, ports, commands, numbers, and negative constraints.\n" +
            "Use these exact Markdown sections:\n" +
            "## Objective\n## Constraints & Rules\n## Verified Facts & Artifacts\n## Work State & Next Move",
        );
        const pred = source.respond(sumChat, {
          maxTokens: 1200,
          temperature: 0.1,
          contextOverflowPolicy: "truncateMiddle",
        });
        ctl.onAborted(() => void pred.cancel());
        const res = await pred;
        prebuiltSummary = (res.nonReasoningContent || res.content || "").trim();
      }

      const resp = await callRustCompactBridge({
        messages: priorMessages,
        context_length: contextLength,
        auto_compact: true,
        trigger_percent: cfg.get("triggerPercent"),
        keep_recent_tokens: cfg.get("keepRecentTokens"),
        force: true,
        force_deep: forceDeep && !prebuiltSummary,
        prebuilt_summary: prebuiltSummary,
        rescue_title: isRescue ? "Rescued Chat" : undefined,
        rescue_to_dir: isRescue
          ? path.join(os.homedir(), ".lmstudio", "conversations")
          : undefined,
        model: modelId,
      });

      status.setState({
        status: "done",
        text: `Compacted ~${resp.tokens_before.toLocaleString()} → ~${resp.tokens_after.toLocaleString()} tok in ${Math.round(resp.report?.latency_ms ?? 0)}ms`,
      });

      const block = ctl.createContentBlock({
        includeInContext: false,
        style: { type: "customLabel", label: "silicon-compact" },
      });
      const rescueNote = resp.rescued_conversation_path
        ? `\n• Fresh low-context LM Studio chat created: ${resp.rescued_conversation_path}\n  (Click it in the left sidebar — your model & plugins are auto-bound!)`
        : "";
      block.appendText(
        `Rust Silicon Compact (${resp.report?.strategy ?? "HybridThreeTier"}):\n` +
          `• Tokens: ~${resp.tokens_before.toLocaleString()} → ~${resp.tokens_after.toLocaleString()} tok (${Math.round(resp.report?.latency_ms ?? 0)}ms, llm_calls=${resp.report?.llm_calls ?? 0})\n` +
          `• Verbatim history archived in ~/.harness-compact/lineage.sqlite${rescueNote}`,
      );
      return;
    }
  }

  // Normal turn: run Rust HybridThreeTier + KV normalization + Tier-3 emergency seal!
  const compactResp = await callRustCompactBridge({
    messages: wireMessages,
    context_length: contextLength,
    auto_compact: cfg.get("autoCompact"),
    trigger_percent: cfg.get("triggerPercent"),
    keep_recent_tokens: cfg.get("keepRecentTokens"),
    force: false,
    model: modelId,
  });

  if (ctl.abortSignal.aborted) return;

  const pct = Math.round((compactResp.tokens_after / contextLength) * 100);
  const prefillStartMs = Date.now();
  const logStartOffset = currentLogByteOffset();
  const prefillLabel = compactResp.compacted
    ? `Silicon Compact (~${compactResp.tokens_before.toLocaleString()} → ~${compactResp.tokens_after.toLocaleString()} tok, ${pct}%) — prefilling [░░░░░░░░░░] 0%`
    : `Silicon Compact (~${compactResp.tokens_after.toLocaleString()} tok, ${pct}%) — prefilling [░░░░░░░░░░] 0%`;
  const prefillStatus = ctl.createStatus({
    status: "loading",
    text: prefillLabel,
  });
  let prefillDone = false;
  let lastKvKeepPct: number | undefined;

  const updatePrefillProgress = (progress: number) => {
    if (prefillDone || ctl.abortSignal.aborted) return;
    const p = Math.max(0, Math.min(1, progress));
    const elapsedSec = (Date.now() - prefillStartMs) / 1000;
    const etaStr = p > 0.03 ? ` · ETA ~${formatEta((elapsedSec / p) * (1 - p))}` : "";
    const tel = readLiveSlotTelemetry(logStartOffset);
    if (tel.kvKeepPct !== undefined) lastKvKeepPct = tel.kvKeepPct;
    const kvStr = lastKvKeepPct !== undefined ? ` · KV reuse ${lastKvKeepPct}%` : "";
    const speedStr = tel.tokPerSec !== undefined ? ` · ${tel.tokPerSec} tok/s` : "";
    try {
      prefillStatus.setState({
        status: "loading",
        text: `Prefilling ~${compactResp.tokens_after.toLocaleString()} tok ${renderBar(p)} ${Math.round(p * 100)}%${speedStr}${kvStr}${etaStr}`,
      });
    } catch {
      // Ignore if controller closed
    }
  };

  const markPrefillDone = () => {
    if (!prefillDone) {
      prefillDone = true;
      const elapsedSec = Math.max(0.1, (Date.now() - prefillStartMs) / 1000);
      const tel = readLiveSlotTelemetry(logStartOffset);
      if (tel.kvKeepPct !== undefined) lastKvKeepPct = tel.kvKeepPct;
      const kvStr = lastKvKeepPct !== undefined ? ` · KV reuse ${lastKvKeepPct}%` : "";
      try {
        prefillStatus.setState({
          status: "done",
          text: `Silicon Compact: ~${compactResp.tokens_after.toLocaleString()} tok (${pct}%) · Prefill ${formatEta(elapsedSec)}${kvStr}`,
        });
      } catch {
        // Ignore if controller closed
      }
    }
  };
  ctl.onAborted(() => {
    if (!prefillDone) {
      prefillDone = true;
      try {
        prefillStatus.setState({ status: "canceled", text: "Prefill canceled" });
      } catch {
        // Ignore
      }
    }
  });

  const view = buildChatFromWire(compactResp.messages);

  if (!isRealModel(source)) {
    const block = ctl.createContentBlock();
    await source.respond(view, {
      signal: ctl.abortSignal,
      onPredictionFragment: (frag) => {
        markPrefillDone();
        block.appendText(frag.content);
      },
    });
    markPrefillDone();
    return;
  }

  let toolSession: { tools: Tool[]; [Symbol.dispose](): void } | undefined;
  try {
    toolSession = (await ctl.startToolUseSession()) as unknown as {
      tools: Tool[];
      [Symbol.dispose](): void;
    };
  } catch {
    toolSession = undefined;
  }

  try {
    const tools = toolSession?.tools ?? [];
    if (tools.length === 0) {
      const block = ctl.createContentBlock();
      const pred = source.respond(view, {
        contextOverflowPolicy: "stopAtLimit",
        onPromptProcessingProgress: (progress) => updatePrefillProgress(progress),
      });
      ctl.onAborted(() => void pred.cancel());
      await block.pipeFrom(pred);
      markPrefillDone();
      return;
    }

    let activeBlock: ReturnType<typeof ctl.createContentBlock> | undefined;
    let thinkingBlock: ReturnType<typeof ctl.createContentBlock> | undefined;
    const mainBlock = () => (activeBlock ??= ctl.createContentBlock());

    await source.act(view, tools, {
      signal: ctl.abortSignal,
      contextOverflowPolicy: "stopAtLimit",
      onPromptProcessingProgress: (_roundIndex, progress) => updatePrefillProgress(progress),
      // FIXED BUG from rootmonster/context-compressor:
      // NEVER return a result when `request` is undefined (LM Studio SDK rejects it)!
      handleInvalidToolRequest: (error, request) => {
        markPrefillDone();
        if (ctl.abortSignal.aborted) return;
        const firstLine = (error.message || String(error)).split(/\r?\n/)[0].slice(0, 200);
        ctl.createStatus({
          status: "error",
          text: `Invalid tool call${request ? ` (${request.name})` : ""}: ${firstLine}`,
        });
        if (!request) {
          return undefined;
        }
        return `Tool call error: ${firstLine}. Fix arguments and retry.`;
      },
      onRoundStart: (roundIndex) => {
        if (roundIndex > 0) activeBlock = undefined;
      },
      onPredictionFragment: (fragment) => {
        markPrefillDone();
        if (ctl.abortSignal.aborted) return;
        if (fragment.reasoningType === "none") {
          thinkingBlock = undefined;
          mainBlock().appendText(fragment.content, { tokensCount: fragment.tokensCount });
        } else {
          thinkingBlock ??= ctl.createContentBlock({
            includeInContext: false,
            style: { type: "thinking" },
          });
          thinkingBlock.appendText(fragment.content, { tokensCount: fragment.tokensCount });
        }
      },
      onToolCallRequestFinalized: (_roundIndex, callId, info) => {
        markPrefillDone();
        if (ctl.abortSignal.aborted) return;
        mainBlock().appendToolRequest({
          callId,
          toolCallRequestId: info.toolCallRequest.id,
          name: info.toolCallRequest.name,
          parameters: info.toolCallRequest.arguments ?? {},
        });
      },
    });
    markPrefillDone();
  } finally {
    try {
      toolSession?.[Symbol.dispose]();
    } catch {
      // Ignore cleanup errors on abort
    }
  }
}
