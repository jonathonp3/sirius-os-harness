export type ChatTool = { name: string; arguments: string; preview?: string };
export type ChatApproval = { id: string; name: string; arguments: string; reason: string };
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
