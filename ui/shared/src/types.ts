export type Provider = {
  id: string;
  label: string;
  model: string;
  endpoint: string;
  key_env?: string | null;
  key_present: boolean;
};

export type ProviderStatus = {
  active: string;
  current_provider: string;
  current_model: string;
  current_endpoint: string;
  current_remote: boolean;
  restart_required: boolean;
  providers: Provider[];
  secrets_path: string;
  remote_hidden?: boolean;
  remote_opt_in?: boolean;
  stop_local_when_remote?: boolean;
};

export type ProviderTestResult = {
  ok: boolean;
  endpoint: string;
  model: string;
  key_present: boolean;
  latency_ms: number;
  message: string;
};

export type ProviderTestInput = {
  profile?: string;
  provider?: string;
  endpoint?: string;
  model?: string;
  key?: string;
};

export type ChatRequest = {
  prompt: string;
  session?: string;
  workspace?: string;
  attachments?: { name: string; data: string }[];
  effort?: "off" | "low" | "high" | "max";
  tool_profile?: "lean" | "full";
  teamwork?: boolean;
  mode?: "chat" | "orchestrator";
  plan?: boolean;
  web?: boolean;
  documents?: boolean;
  permission?: "read-only" | "workspace-write" | "full-access" | "accept-edits";
  disabledSkills?: string[];
  disabled_skills?: string[];
  disabledPlugins?: string[];
  disabled_plugins?: string[];
};

export type MemoryEntry = {
  id: number;
  scope: string;
  kind: string;
  text: string;
  tags: string;
  source: string;
  created_at: number;
  pinned: boolean;
};

export type SessionSummary = {
  snippet?: string;
  id: string;
  title?: string | null;
  model?: string;
  created_at?: number;
  updated_at?: number;
  pinned?: boolean;
  message_count?: number;
  workspace?: string;
  workspace_name?: string;
};

export type HarnessEvent =
  | { type: "session"; session: string }
  | { type: "queued"; position: number; slots: number }
  | { type: "token"; text: string }
  | { type: "reasoning"; text: string }
  | { type: "step"; step: number }
  | { type: "tool_call"; name: string; arguments: string }
  | { type: "tool_result"; chars: number; preview: string }
  | { type: "notice"; message: string }
  | { type: "loop_diagnostic"; kind: string; detail: string }
  | { type: "subagent"; task_id: string; state: string; detail: string }
  | { type: "approval"; id: string; name: string; arguments: string; reason: string }
  | { type: "done"; session: string; prompt_tokens: number; completion_tokens: number; cached_tokens: number }
  | { type: "error"; message: string };

export type ProfileInfo = {
  name: string;
  model: string;
  provider?: string | null;
  think: boolean;
  context_limit?: number | null;
  max_tokens?: number | null;
};

export type ProfilesResponse = {
  profiles: ProfileInfo[];
  active: string;
  source: string;
};

export type LocalRuntime = {
  selected?: Record<string, unknown>;
  active?: string;
  healthy?: boolean;
  quant?: string | null;
  n_ctx?: number | null;
  slots?: number | null;
  vision?: boolean;
  projector?: string | null;
  tune?: Record<string, unknown> | null;
};

export type LocalRuntimeCheck = {
  id: string;
  label: string;
  status: string;
  detail: string;
};

export type LocalRuntimeDoctor = {
  ok: boolean;
  healthy: boolean;
  service: string;
  active: string;
  checks: LocalRuntimeCheck[];
};

export type ModelShard = {
  index: number;
  count: number;
  name: string;
  path: string;
  size: number;
  present: boolean;
};

export type ModelCompanion = {
  path: string;
  name: string;
  size: number;
  source: string;
  present: boolean;
};

export type LocalModelDetails = {
  name: string;
  alias: string;
  path: string;
  size: number;
  quant?: string | null;
  architecture?: string | null;
  split_count: number;
  shards: ModelShard[];
  missing_shards: string[];
  mmproj?: ModelCompanion | null;
  ple?: ModelCompanion | null;
  vision: boolean;
  selected: boolean;
  tuning: Record<string, unknown>;
  active: boolean;
  healthy: boolean;
};

export type BenchmarkRun = {
  cold?: boolean;
  prompt_tokens?: number;
  prompt_ms?: number;
  prefill_tps?: number;
  completion_tokens?: number;
  completion_ms?: number;
  decode_tps?: number;
  wall_s?: number;
  source?: string;
};

export type BenchmarkEntry = {
  at?: string;
  model?: string;
  quant?: string;
  n_ctx?: number;
  slots?: number;
  max_tokens?: number;
  ctx_size?: number;
  gpu_layers?: number;
  cold?: BenchmarkRun;
  warm?: BenchmarkRun;
};

export type TuneEntry = {
  at?: string;
  round?: string;
  settings?: Record<string, unknown>;
  run?: BenchmarkRun | null;
  best?: Record<string, unknown>;
};

export type PerformanceHistory = {
  benchmarks: BenchmarkEntry[];
  tune: TuneEntry[];
  selected?: Record<string, unknown>;
  active?: string;
  healthy?: boolean;
};

export type ModelCompareSide = {
  path: string;
  alias: string;
  quant?: string | null;
  architecture?: string | null;
  size: number;
  content: string;
  prompt_tokens?: number | null;
  completion_tokens?: number | null;
  wall_ms: number;
};

export type ModelCompareResult = {
  prompt: string;
  max_tokens: number;
  left: ModelCompareSide;
  right: ModelCompareSide;
  original_restored: boolean;
  restore_error?: string | null;
};

export type DocumentSource = {
  workspace: string;
  path: string;
  kind: string;
  added_at: number;
};

export type DocumentFile = {
  path: string;
  source: string;
  title: string;
  size: number;
  chunks: number;
  indexed_at: number;
  error?: string | null;
};

export type DocumentIndexReport = {
  indexed: number;
  unchanged: number;
  removed: number;
  chunks: number;
  errors: string[];
};

export type DocumentIndexProgress = {
  processed: number;
  total: number;
  current: string;
};

export type DocumentHit = {
  path: string;
  heading: string;
  start_line: number;
  end_line: number;
  text: string;
  token_estimate: number;
};

export type DocumentsResponse = {
  sources: DocumentSource[];
  files: DocumentFile[];
};

export type PromptTemplate = {
  id: string;
  title: string;
  description: string;
  content: string;
  builtin: boolean;
  updated_at: number;
};

export type WorkflowSettings = {
  effort: string;
  teamwork: boolean;
  orchestrator: boolean;
  plan: boolean;
  permission: string;
  web: boolean;
  documents: boolean;
};

export type WorkflowPreset = {
  id: string;
  name: string;
  description: string;
  prompt: string;
  settings: WorkflowSettings;
  updated_at: number;
};

export type SessionMessage = {
  role: string;
  content?: string | null;
  tool_calls?: unknown;
  tool_call_id?: string | null;
};

export type SessionDetail = {
  session: SessionSummary;
  messages: SessionMessage[];
};

export type SyncConfig = {
  mode: string;
  folder: string;
  owner: string;
  server_url: string;
  token: string;
  last_sync_at: number;
};

export type SharedSession = {
  owner: string;
  owner_id: string;
  id: string;
  title: string;
  model: string;
  workspace_name: string;
  message_count: number;
  updated_at: number;
};

export type SyncReport = {
  owner: string;
  folder: string;
  pushed: number;
  pulled: number;
  unchanged: number;
  shared: SharedSession[];
  synced_at: number;
};

export type SyncStatus = {
  config: SyncConfig;
  shared: SharedSession[];
  shared_error?: string | null;
};

export type SkillInfo = { name: string; description: string };
export type PluginInfo = { name: string; description: string };
export type McpVerifyResult = {
  name: string;
  state: "running" | "idle";
  running?: boolean;
  tools?: string[];
  tool_count?: number;
  error?: string;
};

export type McpStatus = {
  servers: { name: string; transport: string; running: boolean; state: "running" | "idle"; tools: { name: string; call_name: string; description: string }[] }[];
  failures: { name: string; error: string }[];
  tool_count: number;
};
export type AutomationTask = {
  id: string; title: string; prompt: string; frequency: string; time: string;
  paused?: boolean; ended?: boolean; next_run?: string | null; last_run?: string | null;
};

export type Workspace = {
  id: string;
  name: string;
  path: string;
  builtin: boolean;
};

export type WorkspaceEntry = {
  name: string;
  path: string;
  is_dir: boolean;
  size: number;
};

export type WorkspaceFile = {
  path: string;
  content: string;
};

export type ManagedModel = {
  id: string;
  name: string;
  context_window?: number | null;
  max_tokens?: number | null;
};

export type ManagedProvider = {
  id: string;
  display_name: string;
  base_url: string;
  api: string;
  api_key_env: string;
  key_present: boolean;
  models: ManagedModel[];
};

export type DiscoveredModel = {
  id: string;
  name: string;
  context_window?: number | null;
  max_tokens?: number | null;
};
