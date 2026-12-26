import type { Dispatch, MutableRefObject, SetStateAction } from "react";
import { client } from "../api";
import type { HarnessEvent } from "../types";
import type { ApprovalDecision, ChatApproval, ChatItem, LoopDiagnostic, SubagentInfo } from "./chat";

interface ChatEventContext {
  session: MutableRefObject<string | undefined>;
  approvalMode: MutableRefObject<"none" | "count" | "session">;
  approvalRemaining: MutableRefObject<number>;
  collapseWork: string;
  update: (id: string, patch: (item: ChatItem) => ChatItem) => void;
  setActiveSession: Dispatch<SetStateAction<string | undefined>>;
  setSubagents: Dispatch<SetStateAction<Record<string, SubagentInfo>>>;
  setError: Dispatch<SetStateAction<string>>;
  setBusy: Dispatch<SetStateAction<boolean>>;
  setCollapsedWork: Dispatch<SetStateAction<Set<string>>>;
  refresh: () => void;
  onDone?: (session: string, assistantId: string) => void;
  onLoopDiagnostic?: (diagnostic: LoopDiagnostic) => void;
}

export function handleChatEvent(id: string, event: HarnessEvent, context: ChatEventContext) {
  if (event.type === "session") {
    context.session.current = event.session;
    context.setActiveSession(event.session);
  }
  if (event.type === "token") {
    context.update(id, (item) => ({
      ...item,
      text: item.text + event.text,
    }));
  }
  if (event.type === "reasoning") {
    context.update(id, (item) => item.text ? item : ({ ...item, reasoning: (item.reasoning ?? "") + event.text }));
  }
  if (event.type === "tool_call") {
    context.update(id, (item) => ({ ...item, tools: [...(item.tools ?? []), { name: event.name, arguments: event.arguments }] }));
  }
  if (event.type === "tool_result") {
    context.update(id, (item) => {
      const tools = [...(item.tools ?? [])];
      const last = tools[tools.length - 1];
      if (last) last.preview = event.preview;
      return { ...item, tools };
    });
  }
  if (event.type === "approval") {
    if (context.approvalMode.current === "session" || (context.approvalMode.current === "count" && context.approvalRemaining.current > 0)) {
      if (context.approvalMode.current === "count") context.approvalRemaining.current -= 1;
      void client().approve(event.id, true);
      context.update(id, (item) => ({ ...item, text: `${item.text}\n\n[auto-approved: ${event.name}]` }));
    } else {
      context.update(id, (item) => ({ ...item, approval: event }));
    }
  }
  if (event.type === "notice") {
    context.update(id, (item) => ({ ...item, text: `${item.text}\n\n[${event.message}]` }));
  }
  if (event.type === "loop_diagnostic") {
    context.onLoopDiagnostic?.({ kind: event.kind, detail: event.detail });
  }
  if (event.type === "subagent") {
    context.setSubagents((current) => ({
      ...current,
      [event.task_id]: { task_id: event.task_id, state: event.state, detail: event.detail },
    }));
  }
  if (event.type === "error") {
    context.setError(event.message);
    context.update(id, (item) => ({ ...item, text: `${item.text}\n\nError: ${event.message}`, reasoning: undefined }));
  }
  if (event.type === "done") {
    context.setBusy(false);
    context.approvalMode.current = "none";
    context.approvalRemaining.current = 0;
    context.session.current = event.session;
    context.setActiveSession(event.session);
    if (context.collapseWork === "completion") {
      context.setCollapsedWork((current) => new Set(current).add(id));
    }
    context.refresh();
    context.onDone?.(event.session, id);
  }
}

export async function terminateChatSubagent(
  taskId: string,
  context: {
    setSubagents: Dispatch<SetStateAction<Record<string, SubagentInfo>>>;
    setError: Dispatch<SetStateAction<string>>;
  },
) {
  try {
    await client().terminateSubagent(taskId);
    context.setSubagents((current) => ({
      ...current,
      [taskId]: { ...current[taskId], task_id: taskId, state: "terminated", detail: "terminated by user" },
    }));
  } catch (err) {
    context.setError(String(err));
  }
}

export async function decideChatApproval(
  approval: ChatApproval,
  decision: boolean,
  mode: ApprovalDecision,
  context: {
    approvalMode: MutableRefObject<"none" | "count" | "session">;
    approvalRemaining: MutableRefObject<number>;
    setError: Dispatch<SetStateAction<string>>;
    setItems: Dispatch<SetStateAction<ChatItem[]>>;
  },
) {
  try {
    if (decision && mode === "count") {
      context.approvalMode.current = "count";
      context.approvalRemaining.current = 5;
    } else if (decision && mode === "session") {
      context.approvalMode.current = "session";
    }
    await client().approve(approval.id, decision);
    context.setItems((current) => current.map((item) =>
      item.approval?.id === approval.id ? { ...item, approval: null } : item));
  } catch (err) {
    context.setError(String(err));
  }
}
