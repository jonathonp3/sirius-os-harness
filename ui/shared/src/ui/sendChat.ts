import type { MutableRefObject, Dispatch, SetStateAction } from "react";
import { client } from "../api";
import type { ChatRequest, HarnessEvent } from "../types";
import type { ChatItem } from "./chat";
import { makeId } from "./chat";

export async function sendChatPrompt(context: {
  prompt: string;
  busy: boolean;
  attachments: { name: string; content: string }[];
  images: { name: string; data: string }[];
  items: ChatItem[];
  collapseWork: string;
  workspace: string;
  session: MutableRefObject<string | undefined>;
  abort: MutableRefObject<AbortController | null>;
  setPrompt: Dispatch<SetStateAction<string>>;
  setAttachments: Dispatch<SetStateAction<{ name: string; content: string }[]>>;
  setImages: Dispatch<SetStateAction<{ name: string; data: string }[]>>;
  setError: Dispatch<SetStateAction<string>>;
  setBusy: Dispatch<SetStateAction<boolean>>;
  setItems: Dispatch<SetStateAction<ChatItem[]>>;
  setCollapsedWork: Dispatch<SetStateAction<Set<string>>>;
  handleEvent: (id: string, event: HarnessEvent) => void;
  request: Omit<ChatRequest, "prompt" | "session" | "workspace" | "attachments">;
}) {
  const text = context.prompt.trim();
  if (!text || context.busy) return;
  const attached = context.attachments.map((file) =>
    `Attached file: ${file.name}\n\`\`\`\n${file.content}\n\`\`\``).join("\n\n");
  const requestText = attached ? `${text}\n\n${attached}` : text;
  const images = context.images;
  context.setPrompt("");
  context.setAttachments([]);
  context.setImages([]);
  context.setError("");
  if (context.collapseWork === "next") {
    context.setCollapsedWork((current) => {
      const next = new Set(current);
      context.items.filter((item) => item.role === "assistant").forEach((item) => next.add(item.id));
      return next;
    });
  }
  context.setBusy(true);
  const user: ChatItem = { id: makeId(), role: "user", text };
  const assistant: ChatItem = { id: makeId(), role: "assistant", text: "" };
  context.setItems((current) => [...current, user, assistant]);
  const controller = new AbortController();
  context.abort.current = controller;
  try {
    await client().chat({
      prompt: requestText,
      session: context.session.current,
      workspace: context.workspace,
      attachments: images,
      ...context.request,
    }, (event) => context.handleEvent(assistant.id, event), controller.signal);
  } catch (err) {
    if (!controller.signal.aborted) context.setError(String(err));
  } finally {
    context.setBusy(false);
    context.abort.current = null;
  }
}
