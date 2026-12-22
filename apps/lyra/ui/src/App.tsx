import { useEffect, useRef, useState } from "react";
import { client } from "@sirius/harness-ui";
import { Markdown } from "./Markdown";
import { CommandPalette } from "./CommandPalette";
import { FileBrowser } from "./FileBrowser";
import { ImagePanel } from "./ImagePanel";
import { findPaths } from "./paths";
import { PathLinks } from "./PathLinks";
import { McpPanel } from "./McpPanel";
import { TasksPanel } from "./TasksPanel";
import { ToolPanel } from "./ToolPanel";
import { ModelSettings } from "./ModelSettings";
import { TunablesSettings } from "./TunablesSettings";
import { MemoryPanel } from "./MemoryPanel";
import { HelpPanel } from "./HelpPanel";
import { DocumentsPanel } from "./DocumentsPanel";
import { LibraryPanel } from "./LibraryPanel";
import { SessionComparePanel } from "./SessionComparePanel";
import { SyncPanel } from "./SyncPanel";
import { RemoteSettings } from "./RemoteSettings";
import { PerformancePanel } from "./PerformancePanel";
import { ModelComparePanel } from "./ModelComparePanel";
import type { Command } from "./CommandPalette";
import denebIcon from "./assets/lyra-icon-512.png";
import { useCustomThemes, CUSTOM_PREFIX } from "./customThemes";
import { useFollowScroll } from "./useFollowScroll";
import { desktop } from "./desktop";
import type { HarnessEvent, ProfilesResponse, ProviderStatus, SessionSummary, SkillInfo, PluginInfo, WorkflowSettings, Workspace } from "@sirius/harness-ui";

type ToolItem = { name: string; arguments: string; preview?: string };
type Approval = { id: string; name: string; arguments: string; reason: string };
type Item = {
  id: string;
  role: "user" | "assistant" | "notice";
  text: string;
  messageIndex?: number;
  reasoning?: string;
  tools?: ToolItem[];
  approval?: Approval | null;
};
type SubagentInfo = { task_id: string; state: string; detail: string };

const makeId = () => crypto.randomUUID();

/**
 * One-line summary of a reasoning trace, shown while the block is collapsed.
 * Mirrors DeepSeek Harness: use the first non-empty line, strip Markdown
 * emphasis, and cap the length so the row stays a single line.
 */
function reasoningSummary(text: string, limit = 120): string {
  const line = text.split(/\r?\n/).map((part) => part.trim()).find((part) => part.length > 0) ?? "";
  const plain = line.replaceAll("**", "").replace(/^[#>*\-\s]+/, "").trim();
  return plain.length > limit ? `${plain.slice(0, limit - 1)}…` : plain;
}

/**
 * Bounded preview of tool arguments for the approval box. The box grows to fit
 * its content, so an unbounded payload pushes the buttons off screen. Cap it
 * at a few lines and characters and mark the truncation.
 */
function approvalPreview(text: string, maxLines = 6, maxChars = 400): string {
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

function transcriptText(items: Item[]): string {
  return items
    .filter((item) => item.text.trim())
    .map((item) => {
      const role = item.role === "assistant" ? "Lyra" : item.role === "user" ? "You" : "Tool";
      return `${role}:\n${item.text}`;
    })
    .join("\n\n");
}

const EMOJIS = ["😀", "😄", "😁", "😂", "🤣", "😊", "😍", "🤔", "👍", "👎", "👏", "🙏", "❤️", "🔥", "✅", "❌", "⚠️", "💡", "📌", "🚀", "🎉", "👀", "💬", "📎"];

export function App() {
  const [providers, setProviders] = useState<ProviderStatus | null>(null);
  const [profiles, setProfiles] = useState<ProfilesResponse | null>(null);
  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const [workspaces, setWorkspaces] = useState<Workspace[]>([]);
  const [workspace, setWorkspace] = useState(() => localStorage.getItem("altair-workspace") ?? "home");
  const [activeSession, setActiveSession] = useState<string | undefined>(undefined);
  const restoredSession = useRef(false);
  const [sessionQuery, setSessionQuery] = useState("");
  const [searchResults, setSearchResults] = useState<SessionSummary[]>([]);
  const [openWorkspaces, setOpenWorkspaces] = useState<string[]>(() => {
    try { return JSON.parse(localStorage.getItem("altair-workspace-tabs") || "[]"); } catch { return []; }
  });
  const [workspaceDraft, setWorkspaceDraft] = useState<string | null>(null);
  const [workspaceError, setWorkspaceError] = useState("");
  const [selectMode, setSelectMode] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [helpOpen, setHelpOpen] = useState(false);
  const [appInfo, setAppInfo] = useState<{ name: string; version: string; appId: string; electron: string; chrome: string } | null>(null);
  const [theme, setTheme] = useState(() => {
    const saved = localStorage.getItem("altair-theme") ?? "dark";
    // A `custom-<id>` value is resolved against the themes on disk by
    // `useCustomThemes`; anything else must be a known built-in.
    if (saved.startsWith(CUSTOM_PREFIX)) return saved;
    return ["dark", "light", "cobalt", "solarized", "kimi", "sweet", "xterm", "dracula", "nord", "catppuccin-frappe", "everblush", "horizon", "ir-black"].includes(saved) ? saved : "dark";
  });
  const { themes: customThemes } = useCustomThemes(theme);
  const [effort, setEffort] = useState(() => localStorage.getItem("altair-effort") ?? "high");
  const [spellEnabled, setSpellEnabled] = useState(() => localStorage.getItem("altair-spell") !== "off");
  const [screenSize, setScreenSize] = useState(() => localStorage.getItem("altair-screen-size") ?? "100");
  const [exportFormat, setExportFormat] = useState(() => localStorage.getItem("altair-export-format") ?? "md");
  const [teamwork, setTeamwork] = useState(() => localStorage.getItem("altair-teamwork") ?? "off");
  const [orchestrator, setOrchestrator] = useState(() => localStorage.getItem("altair-orchestrator") ?? "off");
  const [plan, setPlan] = useState(() => localStorage.getItem("altair-plan") ?? "off");
  const [webResearch, setWebResearch] = useState(() => localStorage.getItem("altair-web-research") === "on" ? "on" : "off");
  const [documentRag, setDocumentRag] = useState(() => localStorage.getItem("altair-document-rag") === "on" ? "on" : "off");
  const [permissionMode, setPermissionMode] = useState(() => localStorage.getItem("altair-permission") ?? "full-access");
  const [workDetail, setWorkDetail] = useState(() => {
    const saved = localStorage.getItem("altair-work-detail");
    return saved === "compact" || saved === "standard" || saved === "verbose" ? saved : "detailed";
  });
  const [collapseWork, setCollapseWork] = useState(() => localStorage.getItem("altair-collapse-work") === "next" ? "next" : "completion");
  const [collapsedWork, setCollapsedWork] = useState<Set<string>>(() => new Set());
  const [gitRepositories, setGitRepositories] = useState<string[]>([]);
  const [gitPermissionStatus, setGitPermissionStatus] = useState("");
  const [memoryOpen, setMemoryOpen] = useState(false);
  const [documentsOpen, setDocumentsOpen] = useState(false);
  const [libraryOpen, setLibraryOpen] = useState(false);
  const [compareOpen, setCompareOpen] = useState(false);
  const [compareIds, setCompareIds] = useState<string[]>([]);
  const [syncOpen, setSyncOpen] = useState(false);
  const [performanceOpen, setPerformanceOpen] = useState(false);
  const [modelCompareOpen, setModelCompareOpen] = useState(false);
  const [emojiOpen, setEmojiOpen] = useState(false);
  const [subagents, setSubagents] = useState<Record<string, SubagentInfo>>({});
  const [sidebarWidth, setSidebarWidth] = useState(() => Number(localStorage.getItem("altair-sidebar-width")) || 300);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [filesOpen, setFilesOpen] = useState(false);
  const [imagesOpen, setImagesOpen] = useState(false);
  const [mcpOpen, setMcpOpen] = useState(false);
  const [tasksOpen, setTasksOpen] = useState(false);
  const [skills, setSkills] = useState<SkillInfo[]>([]);
  const [plugins, setPlugins] = useState<PluginInfo[]>([]);
  const [disabledPlugins, setDisabledPlugins] = useState<string[]>(() => {
    try { return JSON.parse(localStorage.getItem("altair-disabled-plugins") || "[]"); } catch { return []; }
  });
  const [disabledSkills, setDisabledSkills] = useState<string[]>(() => {
    try { return JSON.parse(localStorage.getItem("altair-disabled-skills") || "[]"); } catch { return []; }
  });
  const [toolsOpen, setToolsOpen] = useState(false);
  const [attachments, setAttachments] = useState<{ name: string; content: string }[]>([]);
  const [images, setImages] = useState<{ name: string; data: string }[]>([]);
  const attachInput = useRef<HTMLInputElement>(null);
  const imageInput = useRef<HTMLInputElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [renameText, setRenameText] = useState("");
  const [items, setItems] = useState<Item[]>([]);
  const [feedback, setFeedback] = useState<Record<string, 1 | -1>>({});
  const [feedbackDraft, setFeedbackDraft] = useState<{ itemId: string; reason: string } | null>(null);
  // Follow the agent as it writes. The hook observes the content height, so
  // it keeps up with markdown finishing, code highlighting, and images
  // decoding — not just with a new item being appended.
  const { containerRef: conversationRef, contentRef: conversationContentRef, onScroll: handleConversationScroll, scrollToBottom, following } = useFollowScroll();
  const [prompt, setPrompt] = useState("");
  const [busy, setBusy] = useState(false);
  const [updateStatus, setUpdateStatus] = useState("");
  const [error, setError] = useState("");
  const [copied, setCopied] = useState(false);
  const abort = useRef<AbortController | null>(null);
  const session = useRef<string | undefined>(undefined);
  const approvalMode = useRef<"none" | "count" | "session">("none");
  const approvalRemaining = useRef(0);

  async function refresh() {
    try {
      const [nextProviders, nextProfiles, nextSessions, nextWorkspaces, nextGitRepositories] = await Promise.all([
        client().providers(), client().profiles(), client().sessions(), client().workspaces(), client().gitRepositories(),
      ]);
      setProviders(nextProviders);
      setProfiles(nextProfiles);
      setSessions(nextSessions);
      setWorkspaces(nextWorkspaces);
      setGitRepositories(nextGitRepositories);
      setSkills(await client().skills());
      setPlugins(await client().plugins());
      if (!nextWorkspaces.some((item) => item.id === workspace)) {
        setWorkspace("home");
      }
      setOpenWorkspaces((current) => {
        const valid = current.filter((id) => nextWorkspaces.some((item) => item.id === id));
        const base = valid.length ? valid : [nextWorkspaces.some((item) => item.id === workspace) ? workspace : "home"];
        return base.includes(workspace) ? base : [...base, workspace];
      });
      setError("");
    } catch (err) {
      setError(String(err));
    }
  }

  useEffect(() => {
    void refresh();
  }, []);

  async function addGitRepository() {
    const bridge = desktop();
    const path = bridge?.pickFolder ? await bridge.pickFolder() : window.prompt("Git repository path");
    if (!path) return;
    try {
      setGitRepositories(await client().addGitRepository(path));
      setGitPermissionStatus("Repository allowed.");
      setError("");
    } catch (err) {
      const message = String(err);
      setGitPermissionStatus(message);
      setError(message);
    }
  }

  async function removeGitRepository(path: string) {
    try {
      setGitRepositories(await client().removeGitRepository(path));
      setGitPermissionStatus("Repository removed.");
      setError("");
    } catch (err) {
      const message = String(err);
      setGitPermissionStatus(message);
      setError(message);
    }
  }

  // The local model server starts on demand, so the first providers() call can
  // return an empty current_model while it loads. Poll until it appears rather
  // than leaving the header and Settings on "—" until a manual refresh.
  useEffect(() => {
    if (providers?.current_model) return;
    let cancelled = false;
    const interval = window.setInterval(() => {
      void client().providers().then((next) => {
        if (cancelled) return;
        setProviders(next);
        if (next.current_model) window.clearInterval(interval);
      }).catch(() => {});
    }, 2000);
    const stop = window.setTimeout(() => window.clearInterval(interval), 120_000);
    return () => {
      cancelled = true;
      window.clearInterval(interval);
      window.clearTimeout(stop);
    };
  }, [providers?.current_model]);

  useEffect(() => {
    if (restoredSession.current || !sessions.length) return;
    restoredSession.current = true;
    const saved = localStorage.getItem("lyra-last-session");
    if (!saved) return;
    if (!sessions.some((item) => item.id === saved)) {
      localStorage.removeItem("lyra-last-session");
      return;
    }
    void openSession(saved);
  }, [sessions]);

  useEffect(() => {
    if (activeSession) localStorage.setItem("lyra-last-session", activeSession);
    else localStorage.removeItem("lyra-last-session");
  }, [activeSession]);

  useEffect(() => {
    localStorage.setItem("altair-workspace", workspace);
  }, [workspace]);

  useEffect(() => {
    localStorage.setItem("altair-workspace-tabs", JSON.stringify(openWorkspaces));
  }, [openWorkspaces]);

  useEffect(() => {
    localStorage.setItem("altair-sidebar-width", String(sidebarWidth));
  }, [sidebarWidth]);

  useEffect(() => {
    localStorage.setItem("altair-effort", effort);
    localStorage.setItem("altair-teamwork", teamwork);
    localStorage.setItem("altair-orchestrator", orchestrator);
    localStorage.setItem("altair-plan", plan);
    localStorage.setItem("altair-web-research", webResearch);
    localStorage.setItem("altair-document-rag", documentRag);
    localStorage.setItem("altair-permission", permissionMode);
    localStorage.setItem("altair-work-detail", workDetail);
    localStorage.setItem("altair-collapse-work", collapseWork);
    localStorage.setItem("altair-spell", spellEnabled ? "on" : "off");
    localStorage.setItem("altair-screen-size", screenSize);
    localStorage.setItem("altair-export-format", exportFormat);
    localStorage.setItem("altair-disabled-skills", JSON.stringify(disabledSkills));
    localStorage.setItem("altair-disabled-plugins", JSON.stringify(disabledPlugins));
    const scale = Math.max(0.7, Math.min(1.75, Number(screenSize) / 100 || 1));
    document.body.style.zoom = String(scale);
    document.body.style.width = `calc(100vw / ${scale})`;
    document.body.style.height = `calc(100vh / ${scale})`;
  }, [effort, teamwork, orchestrator, plan, webResearch, documentRag, permissionMode, workDetail, collapseWork, spellEnabled, screenSize, exportFormat, disabledSkills, disabledPlugins]);

  // Orchestrator mode is shared with Vega and Deneb: the server holds it, the
  // local value is only a cache for the first paint.
  useEffect(() => {
    client().mode()
      .then(({ mode }) => setOrchestrator(mode === "orchestrator" ? "on" : "off"))
      .catch(() => { /* older backend, keep the cached value */ });
  }, []);

  function changeOrchestrator(value: string) {
    setOrchestrator(value);
    void client().setMode(value === "on" ? "orchestrator" : "chat").catch(() => { /* keep local */ });
  }

  function applyWorkflowSettings(settings: WorkflowSettings) {
    setEffort(settings.effort);
    setTeamwork(settings.teamwork ? "on" : "off");
    setPlan(settings.plan ? "on" : "off");
    setPermissionMode(settings.permission);
    setWebResearch(settings.web ? "on" : "off");
    setDocumentRag(settings.documents ? "on" : "off");
    if (settings.orchestrator !== (orchestrator === "on")) {
      changeOrchestrator(settings.orchestrator ? "on" : "off");
    }
  }

  function startSidebarResize(event: React.PointerEvent) {
    event.preventDefault();
    const startX = event.clientX;
    const startWidth = sidebarWidth;
    const move = (moveEvent: PointerEvent) => {
      setSidebarWidth(Math.max(220, Math.min(680, startWidth + moveEvent.clientX - startX)));
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }

  // The renderer cannot read the package manifest, so the version comes from
  // the main process. Fetch it when Settings opens rather than on every render.
  useEffect(() => {
    if ((!settingsOpen && !helpOpen) || appInfo) return;
    const bridge = desktop();
    if (!bridge?.appInfo) return;
    void bridge.appInfo().then(setAppInfo).catch(() => { /* no bridge in a browser */ });
  }, [settingsOpen, helpOpen, appInfo]);

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    localStorage.setItem("altair-theme", theme);
  }, [theme]);

  function newChat() {
    setItems([]);
    setFeedback({});
    setFeedbackDraft(null);
    session.current = undefined;
    setActiveSession(undefined);
    restoredSession.current = true;
  }

  function chooseWorkspace(id: string, resetChat = true) {
    setWorkspace(id);
    setOpenWorkspaces((current) => current.includes(id) ? current : [...current, id]);
    if (resetChat && activeSession) newChat();
  }

  function closeWorkspaceTab(id: string) {
    setOpenWorkspaces((current) => {
      if (current.length <= 1) return current;
      const next = current.filter((item) => item !== id);
      if (id === workspace) chooseWorkspace(next[Math.max(0, current.indexOf(id) - 1)]);
      return next;
    });
  }


  async function removeWorkspace(item: Workspace) {
    if (item.builtin) return;
    if (!window.confirm(`Remove workspace \"${item.name}\"? The folder and its files are not deleted.`)) return;
    try {
      await client().deleteWorkspace(item.id);
      const remaining = workspaces.filter((candidate) => candidate.id !== item.id);
      setWorkspaces(remaining);
      const fallback = remaining.find((candidate) => candidate.builtin)?.id ?? "home";
      setOpenWorkspaces((current) => {
        const next = current.filter((id) => id !== item.id);
        return next.length ? next : [fallback];
      });
      if (workspace === item.id) chooseWorkspace(fallback);
      await refresh();
    } catch (err) {
      setError(String(err));
    }
  }

  async function createWorkspaceAt(path: string) {
    const cleaned = path.trim();
    if (!cleaned) return;
    const name = cleaned.replace(/\/$/, "").split("/").filter(Boolean).pop() || "Workspace";
    try {
      const created = await client().createWorkspace(name, cleaned);
      await refresh();
      chooseWorkspace(created.id);
      setWorkspaceDraft(null);
      setWorkspaceError("");
    } catch (err) {
      setWorkspaceError(String(err));
      setError(String(err));
    }
  }

  function addWorkspace() {
    const bridge = desktop();
    if (bridge?.pickFolder) {
      void bridge.pickFolder()
        .then((path) => { if (path) return createWorkspaceAt(path); })
        .catch((err) => setError(String(err)));
      return;
    }
    // Browser/dev fallback: Electron has no window.prompt.
    setWorkspaceError("");
    setWorkspaceDraft("");
  }

  async function submitWorkspace() {
    await createWorkspaceAt(workspaceDraft ?? "");
  }

  async function deleteSelected() {
    if (!selected.size || !window.confirm(`Delete ${selected.size} chat(s)?`)) return;
    try {
      for (const id of Array.from(selected)) {
        await client().deleteSession(id);
      }
      setSessions((current) => current.filter((item) => !selected.has(item.id)));
      setSelected(new Set());
      setSelectMode(false);
    } catch (err) {
      setError(String(err));
    }
  }

  async function exportSelected() {
    for (const id of selected) window.open(client().exportUrl(id, exportFormat), "_blank");
  }

  useEffect(() => {
    const pending = items.find((item) => item.approval)?.approval;
    if (!pending) return;
    const onApprovalKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (target && ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName)) return;
      const key = event.key.toLowerCase();
      if (key === "enter" || key === "a") {
        event.preventDefault();
        void decide(pending, true);
      } else if (key === "d") {
        event.preventDefault();
        void decide(pending, false);
      } else if (key === "u") {
        event.preventDefault();
        void decide(pending, true, "session");
      }
    };
    window.addEventListener("keydown", onApprovalKey);
    return () => window.removeEventListener("keydown", onApprovalKey);
  }, [items]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const mod = event.metaKey || event.ctrlKey;
      if (event.key === "Escape") {
        setPaletteOpen(false);
        setSettingsOpen(false);
      }
      if (mod && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setPaletteOpen((open) => !open);
      }
      if (mod && event.key.toLowerCase() === "n") {
        event.preventDefault();
        newChat();
      }
      if (mod && event.key === ",") {
        event.preventDefault();
        setSettingsOpen(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  function update(id: string, patch: (item: Item) => Item) {
    setItems((current) => current.map((item) => (item.id === id ? patch(item) : item)));
  }

  function handleEvent(id: string, event: HarnessEvent) {
    if (event.type === "session") {
      session.current = event.session;
      setActiveSession(event.session);
    }
    if (event.type === "token") {
      update(id, (item) => ({
        ...item,
        text: item.text + event.text,
        // Keep the reasoning trace. It is collapsed, not discarded, so it stays
        // readable after the answer lands.
      }));
    }
    if (event.type === "reasoning") {
      update(id, (item) => item.text ? item : ({ ...item, reasoning: (item.reasoning ?? "") + event.text }));
    }
    if (event.type === "tool_call") {
      update(id, (item) => ({ ...item, tools: [...(item.tools ?? []), { name: event.name, arguments: event.arguments }] }));
    }
    if (event.type === "tool_result") {
      update(id, (item) => {
        const tools = [...(item.tools ?? [])];
        const last = tools[tools.length - 1];
        if (last) last.preview = event.preview;
        return { ...item, tools };
      });
    }
    if (event.type === "approval") {
      if (approvalMode.current === "session" || (approvalMode.current === "count" && approvalRemaining.current > 0)) {
        if (approvalMode.current === "count") approvalRemaining.current -= 1;
        void client().approve(event.id, true);
        update(id, (item) => ({ ...item, text: `${item.text}\n\n[auto-approved: ${event.name}]` }));
      } else {
        update(id, (item) => ({ ...item, approval: event }));
      }
    }
    if (event.type === "notice") update(id, (item) => ({ ...item, text: `${item.text}\n\n[${event.message}]` }));
    if (event.type === "subagent") {
      setSubagents((current) => ({
        ...current,
        [event.task_id]: { task_id: event.task_id, state: event.state, detail: event.detail },
      }));
    }
    if (event.type === "error") {
      setError(event.message);
      update(id, (item) => ({ ...item, text: `${item.text}\n\nError: ${event.message}`, reasoning: undefined }));
    }
    if (event.type === "done") {
      setBusy(false);
      approvalMode.current = "none";
      approvalRemaining.current = 0;
      session.current = event.session;
      setActiveSession(event.session);
      if (collapseWork === "completion") {
        setCollapsedWork((current) => new Set(current).add(id));
      }
      void refresh();
      const assistantId = id;
      const doneSession = event.session;
      void client().session(doneSession).then((detail) => {
        for (let index = detail.messages.length - 1; index >= 0; index--) {
          if (detail.messages[index].role === "assistant") {
            update(assistantId, (item) =>
              item.role === "assistant" ? { ...item, messageIndex: index } : item);
            break;
          }
        }
      }).catch(() => { /* branch still falls back to the end of the session */ });
    }
  }

  async function copyChat() {
    const text = transcriptText(items);
    if (!text.trim()) {
      setError("Nothing to copy yet.");
      return;
    }
    try {
      const bridge = desktop();
      if (bridge?.copyText) {
        await bridge.copyText(text);
      } else if (navigator.clipboard) {
        await navigator.clipboard.writeText(text);
      } else {
        throw new Error("clipboard is unavailable");
      }
      setError("");
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch (err) {
      setError(`Copy failed: ${String(err)}`);
    }
  }

  function insertEmoji(value: string) {
    const element = textareaRef.current;
    const start = element?.selectionStart ?? prompt.length;
    const end = element?.selectionEnd ?? start;
    const next = `${prompt.slice(0, start)}${value}${prompt.slice(end)}`;
    setPrompt(next);
    setEmojiOpen(false);
    requestAnimationFrame(() => {
      element?.focus();
      element?.setSelectionRange(start + value.length, start + value.length);
    });
  }

  async function send() {
    const text = prompt.trim();
    if (!text || busy) return;
    const attached = attachments.map((file) =>
      `Attached file: ${file.name}\n\`\`\`\n${file.content}\n\`\`\``).join("\n\n");
    const requestText = attached ? `${text}\n\n${attached}` : text;
    setPrompt("");
    setAttachments([]);
    setImages([]);
    setError("");
    if (collapseWork === "next") {
      setCollapsedWork((current) => {
        const next = new Set(current);
        items.filter((item) => item.role === "assistant").forEach((item) => next.add(item.id));
        return next;
      });
    }
    setBusy(true);
    const user: Item = { id: makeId(), role: "user", text };
    const assistant: Item = { id: makeId(), role: "assistant", text: "" };
    setItems((current) => [...current, user, assistant]);
    const controller = new AbortController();
    abort.current = controller;
    try {
      await client().chat({
        prompt: requestText,
        session: session.current,
        workspace,
        attachments: images,
        effort: effort as "off" | "low" | "high" | "max",
        teamwork: teamwork === "on",
        mode: orchestrator === "on" ? "orchestrator" : "chat",
        plan: plan === "on",
        web: webResearch === "on",
        documents: documentRag === "on",
        permission: permissionMode as "read-only" | "workspace-write" | "full-access" | "accept-edits",
        disabledSkills,
        disabledPlugins,
      }, (event) => handleEvent(assistant.id, event), controller.signal);
    } catch (err) {
      if (!controller.signal.aborted) setError(String(err));
    } finally {
      setBusy(false);
      abort.current = null;
    }
  }

  async function terminateSubagent(taskId: string) {
    try {
      await client().terminateSubagent(taskId);
      setSubagents((current) => ({
        ...current,
        [taskId]: { ...current[taskId], task_id: taskId, state: "terminated", detail: "terminated by user" },
      }));
    } catch (err) {
      setError(String(err));
    }
  }

  async function decide(approval: Approval, decision: boolean, mode: "once" | "count" | "session" = "once") {
    try {
      if (decision && mode === "count") {
        approvalMode.current = "count";
        approvalRemaining.current = 5;
      } else if (decision && mode === "session") {
        approvalMode.current = "session";
      }
      await client().approve(approval.id, decision);
      setItems((current) => current.map((item) =>
        item.approval?.id === approval.id ? { ...item, approval: null } : item));
    } catch (err) {
      setError(String(err));
    }
  }

  function addAttachment(name: string, content: string) {
    if (attachments.length >= 4) {
      setError("At most four text attachments per message.");
      return;
    }
    if (content.length > 200_000) {
      setError("Attachment is too large (200 KB text limit).");
      return;
    }
    setAttachments((current) => [...current, { name, content }]);
    setFilesOpen(false);
  }

  // Resolve the selected workspace's directory once, so paths the agent
  // reports relative to it can be opened.
  const workspacePath = workspaces.find((item) => item.id === workspace)?.path ?? "";

  function openAgentPath(path: string) {
    const native = (window as Window & {
      altairDesktop?: { openPath?: (p: string, ws?: string) => Promise<{ ok: boolean; error?: string }> };
    }).altairDesktop;
    if (!native?.openPath) {
      setError("Opening files needs the desktop app.");
      return;
    }
    void native.openPath(path, workspacePath).then((result) => {
      if (!result.ok) setError(result.error ?? "Could not open that file.");
    });
  }

  function agentPathMenu(path: string) {
    const native = (window as Window & {
      altairDesktop?: { fileMenu?: (p: string, ws?: string) => Promise<void> };
    }).altairDesktop;
    if (!native?.fileMenu) return;
    void native.fileMenu(path, workspacePath);
  }

  function handleImages(files: FileList | null) {
    if (!files) return;
    for (const file of Array.from(files).slice(0, 4 - images.length)) {
      if (!file.type.startsWith("image/")) continue;
      if (file.size > 8 * 1024 * 1024) {
        setError("Image is too large (8 MB limit).");
        continue;
      }
      const reader = new FileReader();
      reader.onload = () => setImages((current) => [...current, { name: file.name, data: String(reader.result) }]);
      reader.readAsDataURL(file);
    }
  }

  async function handleFiles(files: FileList | null) {
    if (!files) return;
    for (const file of Array.from(files).slice(0, 4)) {
      const content = await file.text();
      addAttachment(file.name, content);
    }
  }

  async function openSession(id: string) {
    try {
      const detail = await client().session(id);
      session.current = id;
      setActiveSession(id);
      if (detail.session.workspace) {
        chooseWorkspace(detail.session.workspace, false);
      }
      setItems(
        detail.messages
          .map((message, index) => ({ message, index }))
          .filter(({ message }) => message.role !== "system")
          .map(({ message, index }) => ({
            id: makeId(),
            role: message.role === "user" ? "user" : message.role === "tool" ? "notice" : "assistant",
            text: message.content ?? "",
            messageIndex: index,
          })),
      );
      setFeedback({});
      setFeedbackDraft(null);
      setError("");
    } catch (err) {
      setError(String(err));
    }
  }

  async function sendFeedback(item: Item, rating: 1 | -1, reason = "") {
    const active = session.current ?? activeSession;
    if (!active) {
      setError("No active session.");
      return;
    }
    const message = item.messageIndex === undefined
      ? `${active}:${item.id}`
      : `${active}:${item.messageIndex}`;
    try {
      await client().feedback(active, message, rating, reason.trim() || undefined);
      setFeedback((current) => ({ ...current, [item.id]: rating }));
      setFeedbackDraft(null);
    } catch (err) {
      setError(String(err));
    }
  }

  async function branchFrom(item: Item) {
    const active = session.current ?? activeSession;
    if (!active) {
      setError("No active session.");
      return;
    }
    try {
      const branch = await client().branchSession(active, item.messageIndex);
      await refresh();
      await openSession(branch.id);
    } catch (err) {
      setError(String(err));
    }
  }

  async function restart() {
    try {
      const native = (window as Window & { altairDesktop?: { restart?: () => Promise<boolean> } }).altairDesktop;
      if (native?.restart) {
        setError("Restarting Lyra…");
        await native.restart();
        return;
      }
      await client().restart();
      setError("Restarting Lyra… waiting for the server");
      for (let i = 0; i < 60; i++) {
        await new Promise((resolve) => setTimeout(resolve, 500));
        try {
          const health = await fetch("/api/health");
          if (health.ok) { window.location.reload(); return; }
        } catch { /* restarting */ }
      }
      setError("Restart timed out. Relaunch Lyra.");
    } catch (err) {
      setError(String(err));
    }
  }

  async function renameSession(id: string) {
    const title = renameText.trim();
    try {
      const updated = await client().updateSession(id, { title });
      setSessions((current) => current.map((item) => item.id === id ? updated : item));
      setRenaming(null);
      setRenameText("");
    } catch (err) {
      setError(String(err));
    }
  }

  async function togglePin(item: SessionSummary) {
    try {
      const updated = await client().updateSession(item.id, { pinned: !item.pinned });
      setSessions((current) => current.map((row) => row.id === item.id ? updated : row));
    } catch (err) {
      setError(String(err));
    }
  }

  async function deleteSession(item: SessionSummary) {
    if (!window.confirm(`Delete “${item.title || item.id}”?`)) return;
    try {
      await client().deleteSession(item.id);
      setSessions((current) => current.filter((row) => row.id !== item.id));
      if (session.current === item.id) {
        session.current = undefined;
        setActiveSession(undefined);
        setItems([]);
      }
    } catch (err) {
      setError(String(err));
    }
  }

  function age(timestamp?: number) {
    if (!timestamp) return "";
    const seconds = Math.max(0, Math.floor(Date.now() / 1000) - timestamp);
    if (seconds < 60) return "now";
    if (seconds < 3600) return `${Math.floor(seconds / 60)}m`;
    if (seconds < 86400) return `${Math.floor(seconds / 3600)}h`;
    return `${Math.floor(seconds / 86400)}d`;
  }

  async function selectProfile(name: string) {
    try {
      await client().selectProfile(name);
      setProfiles((current) => current ? { ...current, active: name } : current);
      setError("Profile saved. Restart Lyra to apply it.");
    } catch (err) {
      setError(String(err));
    }
  }

  async function selectProvider(id: string) {
    try {
      await client().selectProvider(id);
      await refresh();
    } catch (err) {
      setError(String(err));
    }
  }

  useEffect(() => {
    const needle = sessionQuery.trim();
    if (!needle) {
      setSearchResults([]);
      return;
    }
    const timer = window.setTimeout(() => {
      void client().searchSessions(needle, workspace).then(setSearchResults).catch((err) => setError(String(err)));
    }, 220);
    return () => window.clearTimeout(timer);
  }, [sessionQuery, workspace]);

  const visibleSessions = (sessionQuery.trim()
    ? searchResults
    : sessions.filter((item) => item.workspace === workspace || (workspace === "home" && !item.workspace))
  ).slice(0, 40);
  const workflowSettings: WorkflowSettings = {
    effort,
    teamwork: teamwork === "on",
    orchestrator: orchestrator === "on",
    plan: plan === "on",
    permission: permissionMode,
    web: webResearch === "on",
    documents: documentRag === "on",
  };

  return (
    <div className="shell">
      <aside className="sidebar" style={{ width: sidebarWidth }}>
        <div className="sidebar-resizer" onPointerDown={startSidebarResize} title="Drag to resize sessions" />
        <div className="brand"><img className="brand-wordmark brand-icon" src={denebIcon} alt="Lyra" /></div>
        <button className="new-chat" onClick={newChat}>New chat <kbd>⌘N</kbd></button>
        <div className="sidebar-label">Workspaces</div>
        <div className="workspace-list">
          {workspaces.map((item) => (
            <div key={item.id} className="workspace-row-wrap">
              <button
                type="button"
                className={`workspace-row ${item.id === workspace ? "active" : ""}`}
                onClick={() => chooseWorkspace(item.id)}
              >
                <span className="workspace-row-copy">
                  <strong>{item.name}</strong>
                  <small>{item.path}</small>
                </span>
              </button>
              {!item.builtin && (
                <button
                  type="button"
                  className="workspace-remove"
                  title="Remove workspace"
                  aria-label={`Remove ${item.name}`}
                  onClick={() => void removeWorkspace(item)}
                >
                  ×
                </button>
              )}
            </div>
          ))}
        </div>
        <div className="sidebar-label">Sessions</div>
        <input
          className="session-search"
          value={sessionQuery}
          onChange={(event) => setSessionQuery(event.target.value)}
          placeholder="Search sessions…"
        />
        <div className="session-bulk">
          <button onClick={() => { setSelectMode((value) => !value); setSelected(new Set()); }}>{selectMode ? "Done" : "Select"}</button>
          {selectMode && <button onClick={() => setSelected(new Set(visibleSessions.map((item) => item.id)))}>Select all</button>}
          {selectMode && <button onClick={() => void exportSelected()} disabled={!selected.size}>Export</button>}
          {selectMode && <button onClick={() => void deleteSelected()} disabled={!selected.size}>Delete</button>}
          {selectMode && (
            <button
              onClick={() => {
                const ids = Array.from(selected);
                if (ids.length !== 2) return;
                setCompareIds(ids);
                setCompareOpen(true);
              }}
              disabled={selected.size !== 2}
              title="Select exactly two chats to compare"
            >
              Compare
            </button>
          )}
        </div>
        <div className="sessions">
          {visibleSessions.map((item) => (
            <div key={item.id} className={`session-row ${item.id === activeSession ? "active" : ""} ${selected.has(item.id) ? "selected" : ""}`}>
              {selectMode && (
                <input
                  type="checkbox"
                  className="session-check"
                  checked={selected.has(item.id)}
                  onChange={(event) => {
                    setSelected((current) => {
                      const next = new Set(current);
                      if (event.target.checked) next.add(item.id); else next.delete(item.id);
                      return next;
                    });
                  }}
                />
              )}
              {renaming === item.id ? (
                <input
                  className="session-rename"
                  autoFocus
                  value={renameText}
                  onChange={(event) => setRenameText(event.target.value)}
                  onBlur={() => void renameSession(item.id)}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") void renameSession(item.id);
                    if (event.key === "Escape") setRenaming(null);
                  }}
                />
              ) : (
                <button className="session-open" onClick={() => selectMode ? setSelected((current) => {
                  const next = new Set(current);
                  if (next.has(item.id)) next.delete(item.id); else next.add(item.id);
                  return next;
                }) : void openSession(item.id)}>
                  <span className="session-title">{item.title || item.id}</span>
                  <span className="session-meta">{item.message_count ?? 0} msgs · {age(item.updated_at)}</span>
                  {item.snippet && <span className="session-snippet">{item.snippet}</span>}
                </button>
              )}
              <div className="session-actions">
                <button title={item.pinned ? "Unpin" : "Pin"} onClick={() => void togglePin(item)}>{item.pinned ? "★" : "☆"}</button>
                <button title="Rename" onClick={() => { setRenaming(item.id); setRenameText(item.title || ""); }}>✎</button>
                <button title={`Download chat as ${exportFormat}`} onClick={() => window.open(client().exportUrl(item.id, exportFormat), "_blank")}>⇩</button>
                <button title="Delete" onClick={() => void deleteSession(item)}>×</button>
              </div>
            </div>
          ))}
          {!visibleSessions.length && <div className="muted small">{sessionQuery.trim() ? "No matching messages." : "No sessions yet."}</div>}
        </div>
        <div className="sidebar-label">Providers</div>
        {providers?.providers.map((provider) => (
          <button
            key={provider.id}
            className={`provider ${provider.id === providers.current_provider ? "active" : ""}`}
            onClick={() => void selectProvider(provider.id)}
          >
            <span>{provider.label}</span>
            <small>{provider.id === "local" ? "local llama.cpp" : provider.key_present ? "ready" : "missing"}</small>
          </button>
        ))}
        {providers?.restart_required && (
          <div className="restart-box">
            <div className="hint">Restart Lyra to apply provider change.</div>
            <button className="restart-button" onClick={() => void restart()}>Restart Lyra</button>
          </div>
        )}
        <div className="sidebar-label">Profiles</div>
        <select
          className="profile-select"
          value={profiles?.active ?? ""}
          onChange={(event) => void selectProfile(event.target.value)}
        >
          {profiles?.profiles.map((profile) => (
            <option key={profile.name} value={profile.name}>
              {profile.name} · {profile.model}
            </option>
          ))}
        </select>
      </aside>

      <main className="main">
        <header className="topbar">
          <div>
            <strong>{providers?.current_model ?? "Lyra"}</strong>
            <span className="muted"> · {providers?.current_provider ?? "connecting"}</span>
            <span className="workspace-chip">{workspaces.find((item) => item.id === workspace)?.name ?? "Home"}</span>
          </div>
          <div className="topbar-actions">
            <button className="ghost" onClick={() => void refresh()}>Refresh</button>
            <button className="ghost" onClick={() => setFilesOpen(true)}>Files</button>
            <button className="ghost" onClick={() => setDocumentsOpen(true)}>Docs</button>
            <button className="ghost" onClick={() => setSyncOpen(true)}>Sync</button>
            <button className="ghost" onClick={() => setPerformanceOpen(true)}>Performance</button>
            <button className="ghost" onClick={() => setModelCompareOpen(true)}>Compare</button>
            <button className="ghost" onClick={() => setImagesOpen(true)}>Images</button>
            <button className="ghost" onClick={() => setMcpOpen(true)}>MCP</button>
            <button className="ghost" onClick={() => setTasksOpen(true)}>Tasks</button>
            <button className="ghost" onClick={() => setMemoryOpen(true)}>Memory</button>
            <button className="ghost" onClick={() => setToolsOpen(true)}>Tools</button>
            <button className="ghost" onClick={() => setHelpOpen(true)}>Help</button>
            <button className="ghost" onClick={() => setSettingsOpen(true)}>Settings</button>
            <button className="ghost" onClick={() => setPaletteOpen(true)}>⌘K</button>
          </div>
        </header>

        <div className="workspace-tabs">
          {openWorkspaces.map((id) => {
            const item = workspaces.find((candidate) => candidate.id === id);
            return (
              <button key={id} className={`workspace-tab ${id === workspace ? "active" : ""}`} onClick={() => chooseWorkspace(id)}>
                {item?.name ?? id}
                {openWorkspaces.length > 1 && (
                  <span className="tab-close" onClick={(event) => { event.stopPropagation(); closeWorkspaceTab(id); }}>×</span>
                )}
              </button>
            );
          })}
          <button className="workspace-add" onClick={() => void addWorkspace()}>+ workspace</button>
        </div>

        <section className="conversation" ref={conversationRef} onScroll={handleConversationScroll}>
          {/* The observer watches this wrapper, so any height change inside
              the transcript is followed, not just a new item appearing. */}
          <div className="conversation-content" ref={conversationContentRef}>
          {!items.length && (
            <div className="empty">
              <h1>Lyra</h1>
              <p>Local llama.cpp harness. Pick a model in Settings, then ask.</p>
            </div>
          )}
          {items.map((item) => {
            const streaming = busy && item.id === items[items.length - 1]?.id;
            const rating = feedback[item.id];
            return (
            <article key={item.id} className={`message ${item.role}`}>
              <div className="role">{item.role === "assistant" ? "Lyra" : item.role}</div>
              {workDetail === "compact" && (item.reasoning || (item.tools?.length ?? 0) > 0) && (
                <div className="work-hidden">Work hidden · {item.tools?.length ?? 0} tool step(s)</div>
              )}
              {workDetail !== "compact" && item.reasoning && (
                <details
                  className="work-block reasoning-block"
                  open={workDetail === "detailed" || workDetail === "verbose" ? !collapsedWork.has(item.id) : undefined}
                >
                  <summary>
                    <span className="reasoning-label">Thinking</span>
                    {reasoningSummary(item.reasoning) && (
                      <span className="reasoning-summary"> · {reasoningSummary(item.reasoning)}</span>
                    )}
                  </summary>
                  <pre className="thinking-terminal">{item.reasoning}</pre>
                </details>
              )}
              {workDetail !== "compact" && (item.tools?.length ?? 0) > 0 && (
                <details
                  className="work-block"
                  open={workDetail === "detailed" || workDetail === "verbose" ? !collapsedWork.has(item.id) : undefined}
                >
                  <summary>
                    Work{item.tools?.length ? ` · ${item.tools.length} tool step(s)` : ""}
                    {workDetail === "standard" ? " · summary" : ""}
                  </summary>
                  {item.tools?.map((tool, index) => (
                    <details
                      className="tool"
                      key={`${tool.name}-${index}`}
                      open={findPaths(`${tool.arguments}\n${tool.preview ?? ""}`).length > 0}
                    >
                      <summary>{tool.name}</summary>
                      <pre>{tool.arguments}</pre>
                      {tool.preview && (
                        <pre
                          className="preview"
                          onContextMenu={(event) => {
                            const hit = findPaths(tool.preview ?? "")[0];
                            if (!hit) return;
                            event.preventDefault();
                            agentPathMenu(hit.path);
                          }}
                        >
                          {tool.preview}
                        </pre>
                      )}
                      <PathLinks text={`${tool.arguments}\n${tool.preview ?? ""}`} onOpen={openAgentPath} onMenu={agentPathMenu} />
                    </details>
                  ))}
                </details>
              )}
              {item.role === "assistant" ? (
                <>
                  <Markdown
                    text={item.text || (item.approval ? "Approval required." : "…")}
                    onOpenPath={openAgentPath}
                    onPathMenu={agentPathMenu}
                  />
                  {/* The agent usually names the file it wrote in the reply
                      itself, so surface those paths here rather than only
                      inside the collapsed tool block. */}
                  <PathLinks text={item.text ?? ""} onOpen={openAgentPath} onMenu={agentPathMenu} />
                </>
              ) : (
                <>
                  <div className="content">{item.text || (item.approval ? "Approval required." : "…")}</div>
                  {/* Tool output reloaded from a session arrives as a notice,
                      so it needs the same path chips as a live tool block. */}
                  <PathLinks text={item.text ?? ""} onOpen={openAgentPath} onMenu={agentPathMenu} />
                </>
              )}
              {item.approval && (
                <div className="approval">
                  <strong>{item.approval.name}</strong>
                  {item.approval.reason && <p>{item.approval.reason}</p>}
                  {/* Bounded preview so a huge tool payload cannot push the
                      buttons off the bottom of the window. */}
                  <pre className="approval-arguments">{approvalPreview(item.approval.arguments)}</pre>
                  <div className="actions">
                    <button onClick={() => void decide(item.approval!, false)}>Deny</button>
                    <button className="primary" autoFocus onClick={() => void decide(item.approval!, true, "session")}>Until done</button>
                    <button onClick={() => void decide(item.approval!, true)}>Allow</button>
                  </div>
                </div>
              )}
              {item.role === "assistant" && !streaming && (
                <div className="message-actions">
                  <button
                    className={`ghost ${rating === 1 ? "active" : ""}`}
                    title="Good response"
                    aria-label="Good response"
                    aria-pressed={rating === 1}
                    onClick={() => {
                      setFeedbackDraft(null);
                      void sendFeedback(item, 1);
                    }}
                  >
                    👍
                  </button>
                  <button
                    className={`ghost ${rating === -1 ? "active" : ""}`}
                    title="Bad response"
                    aria-label="Bad response"
                    aria-pressed={rating === -1}
                    onClick={() => setFeedbackDraft((current) =>
                      current?.itemId === item.id ? null : { itemId: item.id, reason: "" })}
                  >
                    👎
                  </button>
                  <button
                    className="ghost"
                    title="Branch from this response"
                    aria-label="Branch from this response"
                    disabled={busy}
                    onClick={() => void branchFrom(item)}
                  >
                    Branch
                  </button>
                </div>
              )}
              {feedbackDraft?.itemId === item.id && (
                <div className="feedback-reason">
                  <input
                    autoFocus
                    value={feedbackDraft.reason}
                    placeholder="What was wrong? (optional)"
                    onChange={(event) =>
                      setFeedbackDraft({ itemId: item.id, reason: event.target.value })}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") {
                        event.preventDefault();
                        void sendFeedback(item, -1, feedbackDraft.reason);
                      }
                      if (event.key === "Escape") {
                        setFeedbackDraft(null);
                      }
                    }}
                  />
                  <button onClick={() => void sendFeedback(item, -1, feedbackDraft.reason)}>Send</button>
                  <button className="ghost" onClick={() => setFeedbackDraft(null)}>Cancel</button>
                </div>
              )}
            </article>
            );
          })}
          </div>
          {/* Only offered once the user has scrolled away, so it never
              covers the text while the view is following. */}
          {!following && (
            <button className="jump-to-latest" onClick={scrollToBottom} title="Jump to the latest message">
              ↓ Latest
            </button>
          )}
        </section>

        {error && <div className="error">{error}</div>}

        <footer className="composer">
          {(attachments.length > 0 || images.length > 0) && (
            <div className="attachments">
              {attachments.map((file, index) => (
                <span className="attachment" key={`${file.name}-${index}`}>
                  {file.name}
                  <button onClick={() => setAttachments((current) => current.filter((_, i) => i !== index))}>×</button>
                </span>
              ))}
              {images.map((file, index) => (
                <span className="attachment image-attachment" key={`${file.name}-${index}`}>
                  <img src={file.data} alt="" />
                  {file.name}
                  <button onClick={() => setImages((current) => current.filter((_, i) => i !== index))}>×</button>
                </span>
              ))}
            </div>
          )}
          <textarea
            ref={textareaRef}
            value={prompt}
            onChange={(event) => setPrompt(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && !event.shiftKey) {
                event.preventDefault();
                void send();
              }
            }}
            placeholder="Message Lyra — type here…"
            rows={3}
            spellCheck={spellEnabled}
            lang="en-AU"
          />
          <div className="composer-actions">
            <span className="composer-tools">
              <span className="emoji-anchor">
                <button className="ghost" onClick={() => setEmojiOpen((value) => !value)}>Emoji</button>
                {emojiOpen && (
                  <div className="emoji-popover" role="menu" aria-label="Emoji picker">
                    {EMOJIS.map((emoji) => (
                      <button
                        key={emoji}
                        role="menuitem"
                        onClick={() => insertEmoji(emoji)}
                        title={`Insert ${emoji}`}
                      >
                        {emoji}
                      </button>
                    ))}
                  </div>
                )}
              </span>
              <button className="ghost" onClick={() => setFilesOpen(true)}>Files</button>
              <button className="ghost" onClick={() => setMemoryOpen(true)}>Memory</button>
              <button className="ghost" onClick={() => attachInput.current?.click()}>Attach</button>
              <button className="ghost" onClick={() => imageInput.current?.click()}>Image</button>
              <button
                className="ghost"
                onClick={() => void copyChat()}
                title="Copy the full chat transcript"
                disabled={!items.some((item) => item.text.trim())}
              >
                {copied ? "Copied" : "Copy chat"}
              </button>
              <button className="ghost" onClick={() => setLibraryOpen(true)}>Library</button>
              <input
                ref={imageInput}
                type="file"
                multiple
                accept="image/*"
                hidden
                onChange={(event) => { handleImages(event.target.files); event.target.value = ""; }}
              />
              <input
                ref={attachInput}
                type="file"
                multiple
                accept=".txt,.md,.json,.rs,.ts,.tsx,.js,.jsx,.py,.sh,.toml,.yaml,.yml,.css,.html,.csv,.log"
                hidden
                onChange={(event) => { void handleFiles(event.target.files); event.target.value = ""; }}
              />
              <span className="composer-hint"><kbd>Enter</kbd> send <span>·</span> <kbd>Shift</kbd>+<kbd>Enter</kbd> newline</span>
            </span>
            <button
              className={`spell-toggle ${spellEnabled ? "active" : ""}`}
              onClick={() => setSpellEnabled((value) => !value)}
              title="Toggle spellcheck"
            >
              {spellEnabled ? "Spell ✓" : "Spell"}
            </button>
            <button
              className="ghost"
              onClick={() => {
                const current = session.current;
                if (!current) { setError("Undo: no active session"); return; }
                void client().undo(current).then((result) => {
                  setError(result.message);
                  if (result.prompt) setPrompt(result.prompt);
                  void openSession(current);
                }).catch((err) => setError(String(err)));
              }}
            >Undo</button>
            <button onClick={() => abort.current?.abort()} disabled={!busy}>Stop</button>
            <button className="primary" onClick={() => void send()} disabled={busy}>Send</button>
          </div>
        </footer>
      </main>

      {Object.values(subagents).length > 0 && (
        <aside style={{
          position: "fixed", right: 20, bottom: 20, width: 320, maxHeight: "45vh",
          overflow: "auto", padding: 14, borderRadius: 12, background: "var(--panel, #1a1a1a)",
          border: "1px solid rgba(255,255,255,.15)", zIndex: 40, fontSize: 12,
        }}>
          <strong>Subagents</strong>
          {Object.values(subagents).map((task) => (
            <div key={task.task_id} style={{ marginTop: 8, borderTop: "1px solid rgba(255,255,255,.1)", paddingTop: 8 }}>
              <div style={{ wordBreak: "break-all" }}>{task.task_id}</div>
              <div style={{ opacity: .8 }}>{task.state} · {task.detail}</div>
              {["queued", "running"].includes(task.state) && (
                <button onClick={() => void terminateSubagent(task.task_id)}>Terminate</button>
              )}
            </div>
          ))}
        </aside>
      )}

      <ToolPanel
        open={toolsOpen}
        tools={items.flatMap((item) => item.tools ?? [])}
        onClose={() => setToolsOpen(false)}
      />

      <McpPanel open={mcpOpen} onClose={() => setMcpOpen(false)} />
      <MemoryPanel open={memoryOpen} workspace={workspace} onClose={() => setMemoryOpen(false)} />
      <DocumentsPanel
        open={documentsOpen}
        workspace={workspace}
        workspacePath={workspaces.find((item) => item.id === workspace)?.path ?? ""}
        enabled={documentRag === "on"}
        onEnabledChange={(enabled) => setDocumentRag(enabled ? "on" : "off")}
        onClose={() => setDocumentsOpen(false)}
      />
      <LibraryPanel
        open={libraryOpen}
        prompt={prompt}
        settings={workflowSettings}
        onPromptChange={setPrompt}
        onApplySettings={applyWorkflowSettings}
        onClose={() => setLibraryOpen(false)}
      />
      <SessionComparePanel
        open={compareOpen}
        leftId={compareIds[0]}
        rightId={compareIds[1]}
        onClose={() => setCompareOpen(false)}
      />
      <SyncPanel
        open={syncOpen}
        onClose={() => setSyncOpen(false)}
        onSessionsChanged={() => void refresh()}
      />
      <PerformancePanel open={performanceOpen} onClose={() => setPerformanceOpen(false)} />
      <ModelComparePanel open={modelCompareOpen} onClose={() => setModelCompareOpen(false)} />
      <TasksPanel open={tasksOpen} onClose={() => setTasksOpen(false)} />
      <HelpPanel
        open={helpOpen}
        onClose={() => setHelpOpen(false)}
        providers={providers}
        profiles={profiles}
        appInfo={appInfo}
        onRestart={restart}
      />

      <ImagePanel
        open={imagesOpen}
        workspace={workspace}
        workspacePath={workspaces.find((item) => item.id === workspace)?.path ?? ""}
        onClose={() => setImagesOpen(false)}
      />

      <FileBrowser
        open={filesOpen}
        workspace={workspace}
        workspaces={workspaces}
        workspacePath={workspaces.find((item) => item.id === workspace)?.path ?? ""}
        onWorkspaceChange={chooseWorkspace}
        onClose={() => setFilesOpen(false)}
        onAttach={addAttachment}
      />

      <CommandPalette
        open={paletteOpen}
        onClose={() => setPaletteOpen(false)}
        commands={[
          { id: "new", label: "New chat", hint: "⌘N", run: newChat },
          { id: "copy-chat", label: "Copy chat transcript", run: () => void copyChat() },
          { id: "settings", label: "Open settings", hint: "⌘,", run: () => setSettingsOpen(true) },
          { id: "help", label: "Help and diagnostics", run: () => setHelpOpen(true) },
          { id: "refresh", label: "Refresh providers and sessions", run: () => void refresh() },
          { id: "files", label: "Browse workspace files", run: () => setFilesOpen(true) },
          { id: "documents", label: "Manage documents", run: () => setDocumentsOpen(true) },
          { id: "sync", label: "Sync and sharing", run: () => setSyncOpen(true) },
          { id: "performance", label: "Performance dashboard", run: () => setPerformanceOpen(true) },
          { id: "model-compare", label: "Compare local models", run: () => setModelCompareOpen(true) },
          { id: "library", label: "Prompt and workflow library", run: () => setLibraryOpen(true) },
          { id: "tools", label: "Open tool calls", run: () => setToolsOpen(true) },
          { id: "restart", label: "Restart Lyra", hint: "service", run: () => void restart() },
          ...(profiles?.profiles ?? []).map((profile) => ({
            id: `profile-${profile.name}`,
            label: `Switch profile: ${profile.name}`,
            hint: profile.model,
            run: () => void selectProfile(profile.name),
          })),
          ...(providers?.providers ?? []).map((provider) => ({
            id: `provider-${provider.id}`,
            label: `Switch provider: ${provider.label}`,
            hint: provider.key_present ? "key ready" : "key missing",
            run: () => void selectProvider(provider.id),
          })),
          ...sessions.slice(0, 12).map((item) => ({
            id: `session-${item.id}`,
            label: `Open session: ${item.title || item.id}`,
            hint: `${item.message_count ?? 0} msgs`,
            run: () => void openSession(item.id),
          })),
        ] satisfies Command[]}
      />

      {settingsOpen && (
        <div className="settings-scrim" onClick={() => setSettingsOpen(false)}>
          <aside className="settings-panel" onClick={(event) => event.stopPropagation()}>
            <header>
              <strong>Settings</strong>
              <button className="ghost" onClick={() => setSettingsOpen(false)}>Close</button>
            </header>
            <section>
              <h3>Model</h3>
              <div className="setting-row"><span>Active profile</span><strong>{profiles?.active ?? "—"}</strong></div>
              <div className="setting-row"><span>Model</span><strong>{providers?.current_model ?? "—"}</strong></div>
              <div className="setting-row"><span>Provider</span><strong>{providers?.current_provider ?? "—"}</strong></div>
              <div className="setting-row"><span>Endpoint</span><code>{providers?.current_endpoint ?? "—"}</code></div>
              <label className="setting-field">
                <span>Profile</span>
                <select
                  className="profile-select"
                  value={profiles?.active ?? ""}
                  onChange={(event) => void selectProfile(event.target.value)}
                >
                  {profiles?.profiles.map((profile) => (
                    <option key={profile.name} value={profile.name}>{profile.name}</option>
                  ))}
                </select>
              </label>
            </section>
            <RemoteSettings onChanged={() => void refresh()} />
            <ModelSettings onChanged={refresh} />
            <TunablesSettings />
            <section>
              <h3>Appearance</h3>
              <label className="setting-field">
                <span>Theme</span>
                <select className="profile-select" value={theme} onChange={(event) => setTheme(event.target.value)}>
                  <option value="dark">Night</option>
                  <option value="light">Day</option>
                  <option value="cobalt">Blue Cobalt</option>
                  <option value="solarized">Solarized Dark</option>
                  <option value="kimi">Kimi (Dark Modern)</option>
                  <option value="sweet">Sweet</option>
                  <option value="xterm">Xterm</option>
                  <option value="dracula">Dracula</option>
                  <option value="nord">Nord</option>
                  <option value="catppuccin-frappe">Catppuccin Frappe</option>
                  <option value="cobalt-neon">Cobalt Neon</option>
                  <option value="everblush">Everblush</option>
                  <option value="horizon">Horizon</option>
                  <option value="ir-black">IR Black</option>
                  {/* A plain separator option, not an <optgroup>: an
                      optgroup's label is a group header and cannot be
                      selected, so clicking "Custom" did nothing. A disabled
                      option reads as a heading and is skipped by keyboard
                      navigation. */}
                  {customThemes.length > 0 && (
                    <option disabled value="">── Custom ──</option>
                  )}
                  {customThemes.map((entry) => (
                    <option key={entry.id} value={`${CUSTOM_PREFIX}${entry.id}`}>{entry.name}</option>
                  ))}
                </select>
              </label>
              <label className="setting-field">
                <span>Export format</span>
                <select className="profile-select" value={exportFormat} onChange={(event) => setExportFormat(event.target.value)}>
                  <option value="md">Markdown</option>
                  <option value="json">JSON</option>
                  <option value="html">HTML</option>
                  <option value="text">Text</option>
                </select>
              </label>
              <label className="setting-field">
                <span>Screen size</span>
                <select className="profile-select" value={screenSize} onChange={(event) => setScreenSize(event.target.value)}>
                  <option value="80">80%</option>
                  <option value="90">90%</option>
                  <option value="100">100%</option>
                  <option value="110">110%</option>
                  <option value="125">125%</option>
                  <option value="150">150%</option>
                </select>
              </label>
            </section>
            <section>
              <div className="settings-section-head">
                <h3>Skills</h3>
                {skills.length > 0 && (
                  <button
                    className="ghost"
                    onClick={() => setDisabledSkills(skills.every((skill) => disabledSkills.includes(skill.name)) ? [] : skills.map((skill) => skill.name))}
                  >
                    {skills.every((skill) => disabledSkills.includes(skill.name)) ? "Select all" : "Deselect all"}
                  </button>
                )}
              </div>
              {skills.map((skill) => (
                <label className="setting-row skill-row" key={skill.name}>
                  <span>{skill.name}<small className="muted"> {skill.description}</small></span>
                  <input
                    type="checkbox"
                    checked={!disabledSkills.includes(skill.name)}
                    onChange={(event) => setDisabledSkills((current) => event.target.checked
                      ? current.filter((name) => name !== skill.name)
                      : [...current, skill.name])}
                  />
                </label>
              ))}
              {!skills.length && <div className="muted small">No skills discovered.</div>}
            </section>
            <section>
              <div className="settings-section-head">
                <h3>Plugins</h3>
                {plugins.length > 0 && (
                  <button
                    className="ghost"
                    onClick={() => setDisabledPlugins(plugins.every((plugin) => disabledPlugins.includes(plugin.name)) ? [] : plugins.map((plugin) => plugin.name))}
                  >
                    {plugins.every((plugin) => disabledPlugins.includes(plugin.name)) ? "Select all" : "Deselect all"}
                  </button>
                )}
              </div>
              {plugins.map((plugin) => (
                <label className="setting-row" key={plugin.name}>
                  <span>{plugin.name}<small className="muted"> {plugin.description}</small></span>
                  <input
                    type="checkbox"
                    checked={!disabledPlugins.includes(plugin.name)}
                    onChange={(event) => setDisabledPlugins((current) => event.target.checked
                      ? current.filter((name) => name !== plugin.name)
                      : [...current, plugin.name])}
                  />
                </label>
              ))}
              {!plugins.length && <div className="muted small">No plugin tools discovered.</div>}
            </section>
            <section>
              <h3>Agent</h3>
              <label className="setting-field">
                <span>Effort</span>
                <select className="profile-select" value={effort} onChange={(event) => setEffort(event.target.value)}>
                  <option value="off">Off</option>
                  <option value="low">Low</option>
                  <option value="high">High</option>
                  <option value="max">Max</option>
                </select>
              </label>
              <label className="setting-field">
                <span>Agent teamwork</span>
                <select className="profile-select" value={teamwork} onChange={(event) => setTeamwork(event.target.value)}>
                  <option value="off">Off</option>
                  <option value="on">Enabled</option>
                </select>
              </label>
              <label className="setting-field">
                <span>Orchestrator</span>
                <select className="profile-select" value={orchestrator} onChange={(event) => changeOrchestrator(event.target.value)}>
                  <option value="off">Off</option>
                  <option value="on">On</option>
                </select>
              </label>
              <label className="setting-field">
                <span>Plan mode</span>
                <select className="profile-select" value={plan} onChange={(event) => setPlan(event.target.value)}>
                  <option value="off">Off</option>
                  <option value="on">Read-only planning</option>
                </select>
              </label>
              <label className="setting-field">
                <span>Web research</span>
                <select className="profile-select" value={webResearch} onChange={(event) => setWebResearch(event.target.value)}>
                  <option value="off">Off</option>
                  <option value="on">Enabled (search + fetch + download)</option>
                </select>
              </label>
              <label className="setting-field">
                <span>Use documents in chat</span>
                <select className="profile-select" value={documentRag} onChange={(event) => setDocumentRag(event.target.value)}>
                  <option value="off">Off</option>
                  <option value="on">Enabled</option>
                </select>
              </label>
              <label className="setting-field">
                <span>Edit permissions</span>
                <select className="profile-select" value={permissionMode} onChange={(event) => setPermissionMode(event.target.value)}>
                  <option value="full-access">Full access</option>
                  <option value="accept-edits">Accept edits, ask for shell</option>
                  <option value="workspace-write">Workspace write</option>
                  <option value="read-only">Read only</option>
                </select>
              </label>
              <label className="setting-field">
                <span>Work details</span>
                <select className="profile-select" value={workDetail} onChange={(event) => setWorkDetail(event.target.value)}>
                  <option value="compact">Compact</option>
                  <option value="standard">Standard</option>
                  <option value="detailed">Detailed (default)</option>
                  <option value="verbose">Verbose</option>
                </select>
              </label>
              <label className="setting-field">
                <span>Collapse work details</span>
                <select className="profile-select" value={collapseWork} onChange={(event) => setCollapseWork(event.target.value)}>
                  <option value="completion">On completion</option>
                  <option value="next">On next message</option>
                </select>
              </label>
              <div className="setting-note">Effort is sent as reasoning_effort. Orchestrator exposes only the subagent tool; it plans and delegates instead of editing files.</div>
              <div className="setting-note">Web research enables web_search, web_fetch, and web_download. Web results are untrusted; sources must be cited. Downloads require approval.</div>
              <div className="setting-note">Document retrieval searches only files and folders explicitly added in Docs. Matches are sent with the prompt as untrusted reference text; the index is local.</div>
              <div className="setting-note">Compact hides work details; Standard shows collapsed work summaries; Detailed and Verbose open work until it is collapsed. Collapse work details controls when open work closes.</div>
              <div className="setting-field">
                <span>Git commit/push repositories</span>
                <button onClick={() => void addGitRepository()}>Add repository…</button>
              </div>
              {gitRepositories.length === 0 ? (
                <div className="setting-note">No repositories allowed. Git add, commit and push are blocked until a repository is added here.</div>
              ) : (
                gitRepositories.map((repository) => (
                  <div className="setting-row" key={repository}>
                    <code>{repository}</code>
                    <button onClick={() => void removeGitRepository(repository)}>Remove</button>
                  </div>
                ))
              )}
              <div className="setting-note">Only these repositories may run git add, commit and push. The list persists across restarts and updates.</div>
              {gitPermissionStatus && <div className="setting-note">{gitPermissionStatus}</div>}
            </section>
            {Object.values(subagents).length > 0 && (
              <section>
                <h3>Subagents</h3>
                {Object.values(subagents).map((task) => (
                  <div className="setting-row" key={task.task_id}>
                    <span>{task.task_id}</span>
                    <code>{task.state} · {task.detail}</code>
                    <button onClick={() => void client().terminateSubagent(task.task_id)}>Terminate</button>
                  </div>
                ))}
              </section>
            )}
            <section>
              <h3>Runtime</h3>
              <div className="setting-row"><span>Registry</span><code>{profiles?.source ?? "—"}</code></div>
              <div className="action-row">
                <button onClick={() => {
                  const native = (window as Window & { altairDesktop?: { checkForUpdates?: () => Promise<{ updated: boolean; message: string }> } }).altairDesktop;
                  if (!native?.checkForUpdates) {
                    setUpdateStatus("Updates are available in the native AppImage.");
                    return;
                  }
                  setUpdateStatus("Checking for updates…");
                  void native.checkForUpdates().then((result) => setUpdateStatus(result.message)).catch((error) => setUpdateStatus(String(error)));
                }}>Check for updates</button>
                <button onClick={() => void restart()}>Restart Lyra</button>
              </div>
              {updateStatus && <div className="setting-note">{updateStatus}</div>}
            </section>
            <section>
              <h3>About</h3>
              <div className="setting-row"><span>Application</span><code>{appInfo?.name ?? "Lyra"}</code></div>
              <div className="setting-row"><span>Version</span><code>{appInfo?.version ?? "—"}</code></div>
              <div className="setting-row"><span>Application ID</span><code>{appInfo?.appId ?? "org.siriusos.Lyra"}</code></div>
              <div className="setting-row"><span>Electron</span><code>{appInfo?.electron ?? "—"}</code></div>
              <div className="setting-row"><span>Chromium</span><code>{appInfo?.chrome ?? "—"}</code></div>
              <div className="setting-note">
                Lyra is the Electron client for local llama.cpp models, sharing the Sirius OS Harness engine with Altair and Vega.
              </div>
            </section>
          </aside>
        </div>
      )}
      {workspaceDraft !== null && (
        <div className="settings-scrim" onClick={() => { setWorkspaceDraft(null); setWorkspaceError(""); }}>
          <aside className="settings-panel workspace-dialog" onClick={(event) => event.stopPropagation()}>
            <header>
              <strong>Add workspace</strong>
              <button className="ghost" onClick={() => { setWorkspaceDraft(null); setWorkspaceError(""); }}>Cancel</button>
            </header>
            <section>
              <label className="setting-field">
                <span>Folder path</span>
                <input
                  autoFocus
                  value={workspaceDraft}
                  onChange={(event) => setWorkspaceDraft(event.target.value)}
                  onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); void submitWorkspace(); } }}
                  placeholder="/home/you/project"
                />
              </label>
              <p className="setting-note">The folder must already exist inside your home directory. This registers it; it does not move or create the folder.</p>
              {workspaceError && <div className="error">{workspaceError}</div>}
              <div className="action-row">
                <button onClick={() => { setWorkspaceDraft(null); setWorkspaceError(""); }}>Cancel</button>
                <button className="primary" onClick={() => void submitWorkspace()} disabled={!workspaceDraft.trim()}>Add workspace</button>
              </div>
            </section>
          </aside>
        </div>
      )}
    </div>
  );
}
