import { readSse } from "./sse";
import type { SkillInfo, PluginInfo, McpStatus, McpVerifyResult, AutomationTask } from "./types";
import type { BenchmarkEntry, ChatRequest, DiscoveredModel, DocumentHit, DocumentIndexProgress, DocumentIndexReport, DocumentsResponse, HarnessEvent, LocalModelDetails, LocalRuntime, LocalRuntimeDoctor, ManagedModel, ManagedProvider, MemoryEntry, ModelCompareResult, PerformanceHistory, PromptTemplate, ProviderStatus, ProviderTestInput, ProviderTestResult, ProfilesResponse, SessionDetail, SessionSummary, SyncConfig, SyncReport, SyncStatus, WorkflowPreset, WorkflowSettings, Workspace, WorkspaceEntry, WorkspaceFile } from "./types";

/// Read an error response, preferring the server's `error` field over raw JSON.
async function errorText(response: Response): Promise<string> {
  const text = await response.text();
  try {
    const parsed = JSON.parse(text);
    if (parsed && typeof parsed.error === "string") return parsed.error;
  } catch {
    // Not JSON; fall through to the raw body.
  }
  return text;
}

export class HarnessClient {
  constructor(
    private readonly base = "",
    private readonly token = "",
  ) {}

  private url(path: string): string {
    const url = new URL(path, window.location.origin);
    if (this.token) url.searchParams.set("token", this.token);
    return url.toString();
  }

  private headers(): HeadersInit {
    return { "Content-Type": "application/json" };
  }

  async providers(): Promise<ProviderStatus> {
    const response = await fetch(this.url("/api/providers"), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    return response.json() as Promise<ProviderStatus>;
  }

  async testProvider(input: ProviderTestInput): Promise<ProviderTestResult> {
    const response = await fetch(this.url("/api/providers/test"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify(input),
    });
    if (!response.ok) throw new Error(await errorText(response));
    return response.json() as Promise<ProviderTestResult>;
  }

  async setRemoteRuntime(stopLocalWhenRemote: boolean): Promise<{ stop_local_when_remote: boolean }> {
    const response = await fetch(this.url("/api/remote-runtime"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ stop_local_when_remote: stopLocalWhenRemote }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    return response.json();
  }

  async profiles(): Promise<ProfilesResponse> {
    const response = await fetch(this.url("/api/profiles"), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    return response.json() as Promise<ProfilesResponse>;
  }

  async selectProfile(name: string): Promise<void> {
    const response = await fetch(this.url("/api/profiles"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ name }),
    });
    if (!response.ok) throw new Error(await response.text());
  }

  async gitRepositories(): Promise<string[]> {
    const response = await fetch(this.url("/api/git-repositories"), { headers: this.headers() });
    if (!response.ok) throw new Error(await errorText(response));
    const data = (await response.json()) as { repositories?: string[] };
    return data.repositories ?? [];
  }

  async changeGitRepository(action: "add" | "remove", path: string): Promise<string[]> {
    const response = await fetch(this.url("/api/git-repositories"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ action, path }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    const data = (await response.json()) as { repositories?: string[] };
    return data.repositories ?? [];
  }

  async addGitRepository(path: string): Promise<string[]> {
    return this.changeGitRepository("add", path);
  }

  async removeGitRepository(path: string): Promise<string[]> {
    return this.changeGitRepository("remove", path);
  }

  async selectProvider(id: string): Promise<void> {
    const response = await fetch(this.url("/api/providers/select"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ id }),
    });
    if (!response.ok) throw new Error(await response.text());
  }

  async localModels(): Promise<{
    models?: {
      name: string;
      alias: string;
      path: string;
      size: number;
      selected: boolean;
      quant?: string;
      vision?: boolean;
      mmproj?: string;
      ple?: string;
      split_count?: number;
    }[]
    chat_model?: string
  }> {
    const response = await fetch(this.url("/api/local-models"), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    return response.json()
  }

  async localModelDetails(path: string): Promise<LocalModelDetails> {
    const response = await fetch(
      this.url(`/api/local-models/details?path=${encodeURIComponent(path)}`),
      { headers: this.headers() },
    );
    if (!response.ok) throw new Error(await response.text());
    return response.json() as Promise<LocalModelDetails>;
  }

  async performanceHistory(): Promise<PerformanceHistory> {
    const response = await fetch(this.url("/api/performance"), { headers: this.headers() });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return {
      benchmarks: data.benchmarks ?? [],
      tune: data.tune ?? [],
      selected: data.selected,
      active: data.active,
      healthy: data.healthy,
    };
  }

  async runBenchmark(tokens: number): Promise<BenchmarkEntry> {
    const response = await fetch(this.url("/api/performance/bench"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ tokens }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    return response.json();
  }

  async compareModels(
    left: string,
    right: string,
    prompt: string,
    maxTokens = 512,
  ): Promise<ModelCompareResult> {
    const response = await fetch(this.url("/api/model-compare"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ left, right, prompt, max_tokens: maxTokens }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    return response.json() as Promise<ModelCompareResult>;
  }

  async models(): Promise<unknown> {
    const response = await fetch(this.url("/api/models"), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    return response.json()
  }

  async localRuntime(): Promise<LocalRuntime> {
    const response = await fetch(this.url("/api/local-runtime"), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    return response.json()
  }

  async localRuntimeAction(action: "start" | "stop" | "restart"): Promise<void> {
    const response = await fetch(this.url(`/api/local-runtime/${action}`), {
      method: "POST",
      headers: this.headers(),
    });
    if (!response.ok) throw new Error(await errorText(response));
  }

  async syncMemoryProfile(session: string | null): Promise<{ reset?: boolean; skipped?: string }> {
    const response = await fetch(this.url("/api/memory-profile/sync"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ session }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    return response.json();
  }

  async setRemoteProviders(enabled: boolean): Promise<{
    enabled: boolean;
    restart_required: boolean;
    message?: string;
  }> {
    const response = await fetch(this.url("/api/remote-providers"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ enabled }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    return response.json();
  }

  async localRuntimeDoctor(): Promise<LocalRuntimeDoctor> {
    const response = await fetch(this.url("/api/local-runtime/doctor"), { headers: this.headers() });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return { ...data, checks: data.checks ?? [] };
  }

  async selectLocalModel(path: string): Promise<{ ok?: boolean; active?: string }> {
    const response = await fetch(this.url("/api/local-models/select"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ path }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    return response.json()
  }

  async renameLocalModel(path: string, name: string): Promise<{ ok?: boolean; path?: string; name?: string }> {
    const response = await fetch(this.url("/api/local-models/rename"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ path, name }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    return response.json()
  }

  async deleteLocalModel(path: string): Promise<{ ok?: boolean }> {
    const response = await fetch(this.url("/api/local-models/delete"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ path }),
    });
    if (!response.ok) throw new Error(await response.text());
    return response.json()
  }

  async catalogSearch(query: string): Promise<{ results?: { id: string; downloads?: number; likes?: number; pipeline_tag?: string }[] }> {
    const url = new URL(this.url("/api/model-catalog/search"));
    url.searchParams.set("query", query);
    const response = await fetch(url.toString(), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    return response.json()
  }

  async catalogFiles(repo: string): Promise<{ files?: { name: string; size: number; sha256?: string }[] }> {
    const url = new URL(this.url("/api/model-catalog/files"));
    url.searchParams.set("repo", repo);
    const response = await fetch(url.toString(), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    return response.json()
  }

  async catalogInstall(repo: string, file: string): Promise<{ ok?: boolean; error?: string }> {
    const response = await fetch(this.url("/api/model-catalog/install"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ repo, file }),
    });
    if (!response.ok) throw new Error(await response.text());
    return response.json()
  }

  async catalogStatus(): Promise<{
    state?: string; file?: string; downloaded?: number; total?: number; error?: string
  }> {
    const response = await fetch(this.url("/api/model-catalog/status"), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    return response.json()
  }

  async catalogCancel(): Promise<void> {
    const response = await fetch(this.url("/api/model-catalog/cancel"), {
      method: "POST",
      headers: this.headers(),
    });
    if (!response.ok) throw new Error(await response.text());
  }

  async sessions(): Promise<SessionSummary[]> {
    const response = await fetch(this.url("/api/sessions"), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    const data = (await response.json()) as { sessions?: SessionSummary[] };
    return data.sessions ?? [];
  }

  async searchSessions(q: string, workspace?: string): Promise<SessionSummary[]> {
    const url = new URL(this.url("/api/sessions/search"));
    url.searchParams.set("q", q);
    if (workspace) url.searchParams.set("workspace", workspace);
    const response = await fetch(url.toString(), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    const data = (await response.json()) as { sessions?: SessionSummary[] };
    return data.sessions ?? [];
  }

  async session(id: string): Promise<SessionDetail> {
    const response = await fetch(this.url(`/api/sessions/${encodeURIComponent(id)}`), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    return response.json() as Promise<SessionDetail>;
  }

  async branchSession(id: string, message?: number): Promise<SessionSummary> {
    const response = await fetch(this.url(`/api/sessions/${encodeURIComponent(id)}/branch`), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify(message === undefined ? {} : { message }),
    });
    if (!response.ok) throw new Error(await response.text());
    const data = (await response.json()) as { session: SessionSummary };
    return data.session;
  }

  async feedback(session: string, message: string, rating: 1 | -1, reason?: string): Promise<void> {
    const response = await fetch(this.url("/api/feedback"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ session, message, rating, reason }),
    });
    if (!response.ok) throw new Error(await response.text());
  }

  async workspaces(): Promise<Workspace[]> {
    const response = await fetch(this.url("/api/workspaces"), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    const data = (await response.json()) as { workspaces?: Workspace[] };
    return data.workspaces ?? [];
  }

  async skills(): Promise<SkillInfo[]> {
    const response = await fetch(this.url("/api/skills"), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    const data = (await response.json()) as { skills?: SkillInfo[] };
    return data.skills ?? [];
  }

  async plugins(): Promise<PluginInfo[]> {
    const response = await fetch(this.url("/api/plugins"), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    const data = (await response.json()) as { plugins?: PluginInfo[] };
    return data.plugins ?? [];
  }

  async mcpStatus(): Promise<McpStatus> {
    const response = await fetch(this.url("/api/mcp/status"), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    return response.json() as Promise<McpStatus>;
  }

  async mcpVerify(name: string): Promise<McpVerifyResult> {
    const response = await fetch(this.url("/api/mcp/verify"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ name }),
    });
    if (!response.ok) throw new Error(await response.text());
    return response.json() as Promise<McpVerifyResult>;
  }

  async automations(): Promise<AutomationTask[]> {
    const response = await fetch(this.url("/api/automations"), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    const data = (await response.json()) as { tasks?: AutomationTask[] };
    return data.tasks ?? [];
  }

  async createAutomation(body: { title: string; prompt: string; frequency: string; time: string }): Promise<void> {
    const response = await fetch(this.url("/api/automations"), {
      method: "POST", headers: this.headers(), body: JSON.stringify(body),
    });
    if (!response.ok) throw new Error(await response.text());
  }

  async automationAction(id: string, action: string): Promise<void> {
    const response = await fetch(this.url(`/api/automations/${encodeURIComponent(id)}`), {
      method: "PATCH", headers: this.headers(), body: JSON.stringify({ action }),
    });
    if (!response.ok) throw new Error(await response.text());
  }

  async deleteAutomation(id: string): Promise<void> {
    const response = await fetch(this.url(`/api/automations/${encodeURIComponent(id)}`), {
      method: "DELETE", headers: this.headers(),
    });
    if (!response.ok) throw new Error(await response.text());
  }

  async createWorkspace(name: string, path: string): Promise<Workspace> {
    const response = await fetch(this.url("/api/workspaces"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ name, path }),
    });
    if (!response.ok) throw new Error(await response.text());
    const data = (await response.json()) as { workspace: Workspace };
    return data.workspace;
  }

  /** Remove a workspace registration. The workspace folder is not deleted. */
  async deleteWorkspace(id: string): Promise<void> {
    const response = await fetch(this.url(`/api/workspaces/${encodeURIComponent(id)}`), {
      method: "DELETE", headers: this.headers(),
    });
    if (!response.ok) throw new Error(await response.text());
  }

  async files(id: string, path = ""): Promise<{ path: string; entries: WorkspaceEntry[] }> {
    const url = new URL(this.url(`/api/workspaces/${encodeURIComponent(id)}/files`));
    if (path) url.searchParams.set("path", path);
    const response = await fetch(url.toString(), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    return response.json() as Promise<{ path: string; entries: WorkspaceEntry[] }>;
  }

  async file(id: string, path: string): Promise<WorkspaceFile> {
    const url = new URL(this.url(`/api/workspaces/${encodeURIComponent(id)}/file`));
    url.searchParams.set("path", path);
    const response = await fetch(url.toString(), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    return response.json() as Promise<WorkspaceFile>;
  }

  async writeFile(id: string, path: string, content: string): Promise<void> {
    const url = new URL(this.url(`/api/workspaces/${encodeURIComponent(id)}/file`));
    url.searchParams.set("path", path);
    const response = await fetch(url.toString(), {
      method: "PUT",
      headers: this.headers(),
      body: JSON.stringify({ content }),
    });
    if (!response.ok) throw new Error(await response.text());
  }

  async createEntry(id: string, path: string, name: string, directory: boolean): Promise<void> {
    const response = await fetch(this.url(`/api/workspaces/${encodeURIComponent(id)}/files`), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ path, name, directory }),
    });
    if (!response.ok) throw new Error(await response.text());
  }

  async renameEntry(id: string, from: string, to: string): Promise<void> {
    const response = await fetch(this.url(`/api/workspaces/${encodeURIComponent(id)}/rename`), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ from, to }),
    });
    if (!response.ok) throw new Error(await response.text());
  }

  async deleteEntry(id: string, path: string): Promise<void> {
    const url = new URL(this.url(`/api/workspaces/${encodeURIComponent(id)}/file`));
    url.searchParams.set("path", path);
    const response = await fetch(url.toString(), { method: "DELETE", headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
  }

  async uploadFile(id: string, path: string, file: Blob): Promise<void> {
    const url = new URL(this.url(`/api/workspaces/${encodeURIComponent(id)}/upload`));
    url.searchParams.set("path", path);
    const response = await fetch(url.toString(), {
      method: "POST",
      headers: { "Content-Type": file.type || "application/octet-stream" },
      body: file,
    });
    if (!response.ok) throw new Error(await response.text());
  }

  rawUrl(id: string, path: string): string {
    const url = new URL(this.url(`/api/workspaces/${encodeURIComponent(id)}/raw`));
    url.searchParams.set("path", path);
    return url.toString();
  }

  exportUrl(id: string, format = "text"): string {
    return this.url(`/api/sessions/${encodeURIComponent(id)}/export?format=${encodeURIComponent(format)}`);
  }

  async updateSession(id: string, patch: { title?: string; pinned?: boolean }): Promise<SessionSummary> {
    const response = await fetch(this.url(`/api/sessions/${encodeURIComponent(id)}`), {
      method: "PATCH",
      headers: this.headers(),
      body: JSON.stringify(patch),
    });
    if (!response.ok) throw new Error(await response.text());
    const data = (await response.json()) as { session: SessionSummary };
    return data.session;
  }

  async deleteSession(id: string): Promise<void> {
    const response = await fetch(this.url(`/api/sessions/${encodeURIComponent(id)}`), {
      method: "DELETE",
      headers: this.headers(),
    });
    if (!response.ok) throw new Error(await response.text());
  }

  async chat(
    request: ChatRequest,
    onEvent: (event: HarnessEvent) => void,
    signal?: AbortSignal,
  ): Promise<void> {
    const response = await fetch(this.url("/api/chat"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify(request),
      signal,
    });
    if (!response.ok) throw new Error(await response.text());
    await readSse(response, onEvent);
  }

  async managedProviders(): Promise<ManagedProvider[]> {
    const response = await fetch(this.url("/api/provider-manager"), { headers: this.headers() });
    if (!response.ok) throw new Error(await response.text());
    const data = await response.json();
    return data.providers ?? [];
  }

  async saveManagedProvider(provider: {
    id: string;
    display_name: string;
    base_url: string;
    api: string;
    key?: string;
    models: ManagedModel[];
  }): Promise<ManagedProvider[]> {
    const response = await fetch(this.url("/api/provider-manager"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify(provider),
    });
    if (!response.ok) throw new Error(await response.text());
    const data = await response.json();
    return data.providers ?? [];
  }

  async saveManagedOrder(providers: { id: string; models: string[] }[]): Promise<void> {
    const response = await fetch(this.url("/api/provider-manager/order"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ providers }),
    });
    if (!response.ok) throw new Error(await response.text());
  }

  async discoverManagedModels(base_url: string, key?: string, provider?: string): Promise<DiscoveredModel[]> {
    const response = await fetch(this.url("/api/provider-manager/discover"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ base_url, key, provider }),
    });
    if (!response.ok) throw new Error(await response.text());
    const data = await response.json();
    return data.models ?? [];
  }

  async deleteManagedProvider(id: string): Promise<void> {
    const response = await fetch(this.url(`/api/provider-manager/${encodeURIComponent(id)}`), {
      method: "DELETE",
      headers: this.headers(),
    });
    if (!response.ok) throw new Error(await response.text());
  }

  async restart(): Promise<void> {
    const response = await fetch(this.url("/api/providers/restart"), {
      method: "POST",
      headers: this.headers(),
    });
    if (!response.ok) throw new Error(await response.text());
  }

  async approve(id: string, decision: boolean): Promise<void> {
    const response = await fetch(this.url("/api/approval"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ id, decision }),
    });
    if (!response.ok) throw new Error(await response.text());
  }

  /** The shared agent mode: one setting for Vega, Lyra and Deneb. */
  async mode(): Promise<{ mode: "chat" | "orchestrator" }> {
    const response = await fetch(this.url("/api/mode"), { headers: this.headers() });
    if (!response.ok) throw new Error(await errorText(response));
    return response.json() as Promise<{ mode: "chat" | "orchestrator" }>;
  }

  async setMode(mode: "chat" | "orchestrator"): Promise<{ mode: string }> {
    const response = await fetch(this.url("/api/mode"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ mode }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    return response.json() as Promise<{ mode: string }>;
  }

  async promptPermissions(): Promise<{ enabled: boolean }> {
    const response = await fetch(this.url("/api/prompt-permissions"), { headers: this.headers() });
    if (!response.ok) throw new Error(await errorText(response));
    return response.json() as Promise<{ enabled: boolean }>;
  }

  async setPromptPermissions(enabled: boolean): Promise<{ enabled: boolean }> {
    const response = await fetch(this.url("/api/prompt-permissions"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ enabled }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    return response.json() as Promise<{ enabled: boolean }>;
  }

  async memory(workspace: string): Promise<MemoryEntry[]> {
    const url = new URL(this.url("/api/memory"));
    url.searchParams.set("workspace", workspace);
    const response = await fetch(url.toString(), { headers: this.headers() });
    if (!response.ok) throw new Error(await errorText(response));
    const data = (await response.json()) as { entries?: MemoryEntry[] };
    return data.entries ?? [];
  }

  async documents(workspace: string): Promise<DocumentsResponse> {
    const url = new URL(this.url("/api/documents"));
    url.searchParams.set("workspace", workspace);
    const response = await fetch(url.toString(), { headers: this.headers() });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return { sources: data.sources ?? [], files: data.files ?? [] };
  }

  async addDocumentSource(workspace: string, path: string, includeCode = false): Promise<DocumentIndexReport> {
    const response = await fetch(this.url("/api/documents/sources"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ workspace, path, include_code: includeCode }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return data.report;
  }

  async removeDocumentSource(workspace: string, path: string): Promise<DocumentIndexReport> {
    const response = await fetch(this.url("/api/documents/sources"), {
      method: "DELETE",
      headers: this.headers(),
      body: JSON.stringify({ workspace, path }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return data.report;
  }

  async reindexDocuments(workspace: string): Promise<DocumentIndexReport> {
    const response = await fetch(this.url("/api/documents/reindex"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ workspace }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return data.report;
  }

  async searchDocuments(workspace: string, query: string, limit = 5): Promise<DocumentHit[]> {
    const url = new URL(this.url("/api/documents/search"));
    url.searchParams.set("workspace", workspace);
    url.searchParams.set("q", query);
    url.searchParams.set("limit", String(limit));
    const response = await fetch(url.toString(), { headers: this.headers() });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return data.hits ?? [];
  }

  async documentProgress(workspace: string): Promise<DocumentIndexProgress | null> {
    const url = new URL(this.url("/api/documents/progress"));
    url.searchParams.set("workspace", workspace);
    const response = await fetch(url.toString(), { headers: this.headers() });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return data.progress ?? null;
  }

  async promptTemplates(): Promise<PromptTemplate[]> {
    const response = await fetch(this.url("/api/prompt-templates"), { headers: this.headers() });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return data.templates ?? [];
  }

  async savePromptTemplate(input: {
    id?: string;
    title: string;
    description?: string;
    content: string;
  }): Promise<PromptTemplate> {
    const response = await fetch(this.url("/api/prompt-templates"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify(input),
    });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return data.template;
  }

  async deletePromptTemplate(id: string): Promise<void> {
    const response = await fetch(this.url(`/api/prompt-templates/${encodeURIComponent(id)}`), {
      method: "DELETE",
      headers: this.headers(),
    });
    if (!response.ok) throw new Error(await errorText(response));
  }

  async workflowPresets(): Promise<WorkflowPreset[]> {
    const response = await fetch(this.url("/api/workflow-presets"), { headers: this.headers() });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return data.presets ?? [];
  }

  async saveWorkflowPreset(input: {
    id?: string;
    name: string;
    description?: string;
    prompt: string;
    settings: WorkflowSettings;
  }): Promise<WorkflowPreset> {
    const response = await fetch(this.url("/api/workflow-presets"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify(input),
    });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return data.preset;
  }

  async deleteWorkflowPreset(id: string): Promise<void> {
    const response = await fetch(this.url(`/api/workflow-presets/${encodeURIComponent(id)}`), {
      method: "DELETE",
      headers: this.headers(),
    });
    if (!response.ok) throw new Error(await errorText(response));
  }

  async syncStatus(): Promise<SyncStatus> {
    const response = await fetch(this.url("/api/sync"), { headers: this.headers() });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return {
      config: data.config ?? {
        mode: "folder",
        folder: "",
        owner: "",
        server_url: "",
        token: "",
        last_sync_at: 0,
      },
      shared: data.shared ?? [],
      shared_error: data.shared_error,
    };
  }

  async saveSyncConfig(folder: string, owner: string): Promise<SyncConfig> {
    const response = await fetch(this.url("/api/sync/config"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ folder, owner }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return data.config;
  }

  async saveHostedSyncConfig(serverUrl: string, token: string): Promise<SyncConfig> {
    const response = await fetch(this.url("/api/sync/hosted/config"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ server_url: serverUrl, token }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return data.config;
  }

  async runSync(): Promise<SyncReport> {
    const response = await fetch(this.url("/api/sync/run"), {
      method: "POST",
      headers: this.headers(),
    });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return data.report;
  }

  async importSharedSession(ownerId: string, sessionId: string): Promise<SessionSummary> {
    const response = await fetch(this.url("/api/sync/import"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ owner_id: ownerId, session_id: sessionId }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    const data = await response.json();
    return data.session;
  }

  async pinMemory(id: number, pinned: boolean): Promise<void> {
    const response = await fetch(this.url("/api/memory/pin"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ id, pinned }),
    });
    if (!response.ok) throw new Error(await errorText(response));
  }

  async forgetMemory(id: number): Promise<void> {
    const response = await fetch(this.url(`/api/memory/${id}`), {
      method: "DELETE",
      headers: this.headers(),
    });
    if (!response.ok) throw new Error(await errorText(response));
  }

  async undo(session: string): Promise<{ message: string; prompt?: string }> {
    const response = await fetch(this.url("/api/undo"), {
      method: "POST",
      headers: this.headers(),
      body: JSON.stringify({ session }),
    });
    if (!response.ok) throw new Error(await errorText(response));
    return response.json() as Promise<{ message: string; prompt?: string }>;
  }

  async terminateSubagent(taskId: string): Promise<void> {
    const response = await fetch(this.url(`/api/orchestrator/tasks/${encodeURIComponent(taskId)}/terminate`), {
      method: "POST",
      headers: this.headers(),
    });
    if (!response.ok) throw new Error(await response.text());
  }
}

export function client(): HarnessClient {
  const params = new URLSearchParams(window.location.search);
  const token = params.get("token") ?? localStorage.getItem("harness-token") ?? "";
  if (token) localStorage.setItem("harness-token", token);
  return new HarnessClient("", token);
}
