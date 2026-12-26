import type { Dispatch, MutableRefObject, SetStateAction } from "react";
import type { ChatRequest, HarnessEvent } from "../types";
import type { ApprovalDecision, ChatApproval, ChatItem, LoopDiagnostic, SubagentInfo } from "./chat";
import { decideChatApproval, handleChatEvent, terminateChatSubagent } from "./chatControl";
import { sendChatPrompt } from "./sendChat";

export function useChatController({
  items,
  setItems,
  update,
  prompt,
  busy,
  attachments,
  images,
  workspace,
  session,
  abort,
  approvalMode,
  approvalRemaining,
  collapseWork,
  setPrompt,
  setAttachments,
  setImages,
  setError,
  setBusy,
  setActiveSession,
  setSubagents,
  setCollapsedWork,
  refresh,
  request,
  onDone,
  onLoopDiagnostic,
}: {
  items: ChatItem[];
  setItems: Dispatch<SetStateAction<ChatItem[]>>;
  update: (id: string, patch: (item: ChatItem) => ChatItem) => void;
  prompt: string;
  busy: boolean;
  attachments: { name: string; content: string }[];
  images: { name: string; data: string }[];
  workspace: string;
  session: MutableRefObject<string | undefined>;
  abort: MutableRefObject<AbortController | null>;
  approvalMode: MutableRefObject<"none" | "count" | "session">;
  approvalRemaining: MutableRefObject<number>;
  collapseWork: string;
  setPrompt: Dispatch<SetStateAction<string>>;
  setAttachments: Dispatch<SetStateAction<{ name: string; content: string }[]>>;
  setImages: Dispatch<SetStateAction<{ name: string; data: string }[]>>;
  setError: Dispatch<SetStateAction<string>>;
  setBusy: Dispatch<SetStateAction<boolean>>;
  setActiveSession: Dispatch<SetStateAction<string | undefined>>;
  setSubagents: Dispatch<SetStateAction<Record<string, SubagentInfo>>>;
  setCollapsedWork: Dispatch<SetStateAction<Set<string>>>;
  refresh: () => void;
  request: Omit<ChatRequest, "prompt" | "session" | "workspace" | "attachments">;
  onDone?: (session: string, assistantId: string) => void;
  onLoopDiagnostic?: (diagnostic: LoopDiagnostic) => void;
}) {
  function handleEvent(id: string, event: HarnessEvent) {
    handleChatEvent(id, event, {
      session,
      approvalMode,
      approvalRemaining,
      collapseWork,
      update,
      setActiveSession,
      setSubagents,
      setError,
      setBusy,
      setCollapsedWork,
      refresh,
      onDone,
      onLoopDiagnostic,
    });
  }

  function send() {
    return sendChatPrompt({
      prompt,
      busy,
      attachments,
      images,
      items,
      collapseWork,
      workspace,
      session,
      abort,
      setPrompt,
      setAttachments,
      setImages,
      setError,
      setBusy,
      setItems,
      setCollapsedWork,
      handleEvent,
      request,
    });
  }

  function decide(approval: ChatApproval, decision: boolean, mode: ApprovalDecision = "once") {
    return decideChatApproval(approval, decision, mode, {
      approvalMode,
      approvalRemaining,
      setError,
      setItems,
    });
  }

  function terminateSubagent(taskId: string) {
    return terminateChatSubagent(taskId, { setSubagents, setError });
  }

  return { handleEvent, send, decide, terminateSubagent };
}
