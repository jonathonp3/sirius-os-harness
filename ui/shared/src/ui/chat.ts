export type ChatTool = { name: string; arguments: string; preview?: string };
export type ChatApproval = { id: string; name: string; arguments: string; reason: string };
export type LoopDiagnostic = { kind: string; detail: string };
export type ChatItem = {
  id: string;
  role: "user" | "assistant" | "notice";
  text: string;
  messageIndex?: number;
  reasoning?: string;
  tools?: ChatTool[];
  approval?: ChatApproval | null;
};
export type SubagentInfo = { task_id: string; state: string; detail: string };
export type ApprovalDecision = "once" | "count" | "session";

export function loopKindLabel(kind: string): string {
  switch (kind) {
    case "repeated_tool":
      return "Repeated tool call";
    case "read_loop":
      return "Repeated file read";
    case "assistant_repetition":
      return "Repeated model output";
    case "tool_result_get":
      return "Repeated stored tool retrieval";
    default:
      return "Agent loop";
  }
}

export function loopAdvice(kind: string): string {
  if (kind === "repeated_tool" || kind === "read_loop") {
    return "The model is retrying the same reasoning step rather than making progress. Lower effort one step, use the Lean tool profile, narrow the request, or start a new chat. Raise max steps only if the task genuinely needs more steps.";
  }
  if (kind === "assistant_repetition") {
    return "The model repeated its own generated text. Lower effort, check that the output token budget is not too small, or switch to another model.";
  }
  if (kind === "tool_result_get") {
    return "The model kept retrieving stored tool results. Start a fresh chat, reduce context, or avoid continuing a very long tool trace.";
  }
  return "Review the prompt and current settings, then start a new chat if the guard keeps firing. The guard stops retries before the model burns the full step budget.";
}

export const makeId = () => crypto.randomUUID();

/**
 * One-line summary of a reasoning trace, shown while the block is collapsed.
 * Mirrors DeepSeek Harness: use the first non-empty line, strip Markdown
 * emphasis, and cap the length so the row stays a single line.
 */
export function reasoningSummary(text: string, limit = 120): string {
  const line = text.split(/\r?\n/).map((part) => part.trim()).find((part) => part.length > 0) ?? "";
  const plain = line.replaceAll("**", "").replace(/^[#>*\-\s]+/, "").trim();
  return plain.length > limit ? `${plain.slice(0, limit - 1)}…` : plain;
}

/**
 * Bounded preview of tool arguments for the approval box. The box grows to fit
 * its content, so an unbounded payload pushes the buttons off screen. Cap it
 * at a few lines and characters and mark the truncation.
 */
export function approvalPreview(text: string, maxLines = 6, maxChars = 400): string {
  const trimmed = text.trim();
  if (!trimmed) return "";
  const all = trimmed.split(/\r?\n/);
  let preview = all.slice(0, maxLines).join("\n");
  const truncatedLines = all.length > maxLines;
  const truncatedChars = preview.length > maxChars;
  if (truncatedChars) {
    preview = `${preview.slice(0, maxChars - 1)}…`;
  } else if (truncatedLines) {
    preview = `${preview}\n…`;
  }
  return preview;
}
