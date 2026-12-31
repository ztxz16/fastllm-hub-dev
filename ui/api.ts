import { Channel, invoke, isTauri } from '@tauri-apps/api/core'

export type Target = { os: string; arch: string; backend: string; sm: number; driver: number; cpu: string }
export type Device = { target: Target; protocol: number; installed: Record<string, string> }
type Blob = { sha256: string; bytes: number }
type Artifact = { file: string; content: Blob; full: Blob; deltas: { from_sha256: string; patch: Blob }[] }
export type Package = {
  id: string
  version: string
  kind: 'engine' | 'runtime'
  target: Target
  requires: string[]
  files: Artifact[]
}
export type Snapshot = {
  catalog: { packages: Package[]; channel: string; sequence: number }
  devices: Device[]
}
export type Transfer = {
  component: string
  version: string
  mode: 'delta' | 'full' | 'reuse' | 'shared'
  file: string
  download: Blob | null
  output: Blob
}
export type Plan = { bytes: number; full_bytes: number; transfers: Transfer[] }
export type Action = 'agent_draft' | 'cua_click'
export type Job = {
  job_id: string
  action: Action
  approval_id: string
  expires: number
  simulation: true
  status: 'waiting' | 'simulated' | 'rejected' | 'cancelled' | 'expired'
  preview: { scope: string; detail: string; target: string; risk: string }
}
export type LogItem = { seq: number; at: number; job_id: string; status: Job['status'] }
export type LocalModel = {
  series?: string
  category?: 'text' | 'image' | 'video' | 'world'
  module?: string | null
  download_only?: boolean
  reuse?: { bytes: number; files: number; links: Record<string, number> }
  storage?: string | null
  fixed?: boolean
  draft?: boolean
  draft_id?: string | null
  in_use?: boolean
  imported?: boolean
  id: string
  name: string
  file: string
  repo: string
  managed?: boolean
  verified?: boolean
  revision?: string
  size: number
  quant: string
  intro: string
  status:
    | 'installed'
    | 'available'
    | 'downloading'
    | 'paused'
    | 'pausing'
    | 'verifying'
    | 'invalid'
    | 'queued'
    | 'failed'
  file_count?: number
  task?: {
    action: 'download' | 'verify' | 'repair'
    status: 'queued' | 'downloading' | 'verifying' | 'pausing' | 'paused' | 'failed' | 'done'
    checked: number
    files: number
    current?: string | null
    position?: number | null
  }
  bytes: number
  speed?: number
  error?: string
  engine: string
  supported: boolean
  local?: boolean
}
export type LaunchOptions = {
  engine?: 'auto' | 'fastq4' | 'fastnano' | 'fastdsv41' | 'fastmuse' | 'fasthy4flash'
  devices?: number[]
  gpu_mib?: number
  host_mib?: number
  profile?: 'auto' | 'chat' | 'agent' | 'api' | 'long'
  context?: number
  concurrency?: number
  speculative?: 'auto' | 'off' | 'mtp' | 'dflash2' | 'dspark' | 'dfly'
  vision?: 'auto' | 'on' | 'off'
  threshold?: 'auto' | '0' | '0.1' | '0.2' | '0.3' | '0.5'
  draft_tokens?: number
  prefix_cache?: 'auto' | 'on' | 'off'
  offload?: 'auto' | 'allow' | 'deny'
  memory?: 'auto' | 'strict' | 'pooled'
  kv?: 'auto' | 'fp16' | 'bf16' | 'fp8' | 'fp4'
  precision?: 'auto' | 'w4a4' | 'w4a8' | 'fp8' | 'bf16' | 'a8'
  parallel?: 'auto' | 'tp' | 'pp'
  engram?: 'auto' | 'mmap' | 'cpu'
  chunk?: number
  threads?: number
  resident?: number
}
// Planner state includes zero budgets and empty device lists. Keep only user overrides.
// Threshold "0" is a real setting, unlike a numeric 0 in an automatic field.
export function fixedLaunchOptions(options: LaunchOptions = {}): LaunchOptions {
  return Object.fromEntries(
    Object.entries(options).filter(([, value]) =>
      Array.isArray(value) ? value.length > 0 : value != null && value !== 0 && value !== 'auto',
    ),
  )
}
export type LaunchPreset = { id: string; name: string; options: LaunchOptions }
export type Preflight = {
  limits?: (Partial<Record<'context' | 'concurrency' | 'chunk' | 'threads' | 'draft_tokens', number>> &
    { vision?: boolean; resident?: boolean }) | null
  engram?: string[]
  checking?: boolean
  warning?: string | null
  gpus?: { sm: number; available: number }[]
  host_mib?: number
  dflash?: boolean | null
  parallel?: string[]
  speculative?: string[]
  precision?: string[]
  memory?: string[]
  kv?: string[]
}
type PresetResult = { presets: LaunchPreset[] }
export type PlanChoice = { plan_id: string; candidate: number }
export type LaunchPlan = {
  context: number
  concurrency: number
  prefix_cache: boolean
  speculative: string
  draft_tokens: number
  draft_mode?: 'off' | 'dynamic' | 'fixed' | 'threshold' | 'limited'
  threshold: string
  mode: 'gpu' | 'hybrid'
  memory: string
  kv: string
  precision: string
  engram?: 'cpu' | 'mmap'
  parallel: string
  chunk: number
  resident: number
  estimate_mib: Record<
    'fixed' | 'expert_cache' | 'kv' | 'workspace' | 'graphs' | 'draft' | 'steady' | 'peak' | 'host',
    number
  >
}
export type EngineBuild = { version: string; source: string }
export type LaunchPreview = {
  engine_build?: EngineBuild | null
  status: 'ready'
  plan_id: string
  engine: string
  max_context: number
  draft_limit: number
  dflash?: boolean
  target?: { context: number; concurrency: number; model_limited?: boolean }
  weights_mib?: { vision?: number }
  description: {
    kv: string[]
    parallel: string[]
    memory: string[]
    precision: string[]
    speculative: string[]
    engram?: string[]
    limits?: {
      concurrency?: number
      threads?: number
      chunk?: number
      draft_tokens?: number
      resident?: boolean
      experts?: boolean
      vision?: boolean
      threshold?: boolean
    }
    sm: number
    supported_sms?: number[]
    protocols: string[]
  }
  hardware: { id: number; name: string; free: number; total: number; reclaim: number; sm: number }[]
  devices: number[]
  gpu_mib: number
  host_mib: number
  gpu_short_mib: number
  host_short_mib: number
  plans: LaunchPlan[]
  kvmem?: ({ kv_saved_mib: number; host_delta_mib: number } | null)[]
  commands: string[]
}
export type StorageLocation = {
  library_allowed?: boolean
  id: string
  path: string
  default: boolean
  online: boolean
  volume: number
  reserved: number
  used: number
  free_bytes?: number | null
}
export type ModelSelection = { id: string; parts: string[] }
export type PublishedModel = Pick<
  LocalModel,
  | 'id'
  | 'name'
  | 'file'
  | 'size'
  | 'intro'
  | 'repo'
  | 'revision'
  | 'quant'
  | 'draft'
  | 'draft_id'
  | 'engine'
  | 'series'
  | 'module'
  | 'category'
  | 'download_only'
>
export type ModelImport = { id: string; state: StudioState } | { media: MediaModel }
export type InstallOptions = { storage?: string; draft_revision?: string }
export type SetupOptions = InstallOptions & {
  shared?: {
    draft_revision?: string
    revision?: string
    options: LaunchOptions
    mode: string
    draft: number
    peak: number
    host: number
  }
}
export type Fit = {
  engine_build?: EngineBuild | null
  capacity?: Preflight
  full_gpu_mib?: number
  level: 'gpu' | 'hybrid' | 'review' | 'blocked'
  reason: string
  host_mib?: number
  package?: {
    id: string
    version: string
    source?: string
    bytes: number
    sm: number
    runtime: string[]
    libraries: string[]
  } | null
}
export type Advice = {
  ticket?: string
  checking?: boolean
  error?: string
  gpus?: { name: string; sm: number; total?: number; available: number }[]
  host_mib?: number
  models?: Record<string, Fit>
  support?: Record<string, { revision: string; status: 'verified' | 'incompatible' | 'experimental' }>
  simulations?: Record<string, Record<number, Fit>>
}
type CheckLevel = 'ok' | 'warning' | 'error'
export type Diagnostic = {
  schema: 'fastllm.doctor.v1'
  model: string | null
  status: CheckLevel
  version: string
  os: string
  arch: string
  timestamp: number
  checks: { level: CheckLevel; title: string; detail: string }[]
}
export type MediaAgent = {
  active?: boolean
  status:
    'no_host' | 'no_agent' | 'upgrade' | 'invalid' | 'external' | 'checking' | 'idle' | 'configured' | 'error'
  error?: string | null
  tools: string[]
}
export type MediaOptions = {
  devices?: number[]
  gpu_mib?: number
  host_mib?: number
  generate_only?: boolean
  parallel?: 'tp' | 'sp' | null
  vae_precision?: 'fp16' | 'bf16' | 'fp32' | null
}
export type MediaEdit = { model: MediaModel; create: boolean; resources?: boolean; duplicate?: boolean }
export type ActiveWorld = { id: string; cursor: string; prompt: string; can_move: boolean }
export type WorkInput = {
  id: string
  prompt: string
  width: number
  height: number
  frames?: number
  seconds?: number
  fps?: number
  steps: number
  seed?: number
  first?: string
  last?: string
}
export type Work = Omit<WorkInput, 'first' | 'last'> & {
  group: MediaModel['group']
  frames: number
  action?: string
  entry: string
  model: string
  seed: number
  first: boolean
  last: boolean
  created: number
  elapsed: number
  status: 'queued' | 'in_progress' | 'cancelling' | 'cancelled' | 'failed' | 'completed'
  stage: string
  progress: number
  current: number
  total: number
  error?: string | null
}
export type MediaModel = {
  id: string
  source_id: string
  title: string
  pending_changes?: boolean
  engine: string
  name: string
  group: 'image' | 'video' | 'world'
  file: string
  supported: boolean
  options: MediaOptions
  status: 'idle' | 'loading' | 'ready' | 'stopping'
  error?: string | null
  plan?: Required<Pick<MediaOptions, 'devices' | 'gpu_mib' | 'host_mib'>>
  target_mib: number
  host_default_mib: number
  capabilities: string[]
}
export type MediaPreview = {
  can_save: boolean
  gpus: { id: number; name: string; available: number }[]
  system: number
  plan?: MediaModel['plan'] | null
  error?: string | null
}
export type StudioState = {
  media?: { models: MediaModel[]; error?: string | null; agent: MediaAgent; engines: string[] }
  guided?: boolean
  setup?: {
    id: string
    shared?: boolean
    token: string
    stage: 'installing' | 'checking' | 'downloading' | 'planning' | 'failed'
    error?: string
  } | null
  locations?: StorageLocation[]
  drafts?: LocalModel[]
  assets?: LocalModel[]
  downloads?: { reserved: number; error?: string | null; background: boolean }
  free_bytes?: number | null
  models: LocalModel[]
  engine: {
    status: 'idle' | 'loading' | 'ready' | 'stopping'
    build?: {
      engine: {
        package: string
        version: string
        source: string
        entry_sha256: string
        dependencies: Record<string, string> | null
      } | null
      model_revision: string | null
      draft_revision: string | null
    } | null
    id?: string
    context?: number
    concurrency?: number
    prefix_cache?: boolean
    plan?: LaunchPlan
    options?: LaunchOptions
    protocols?: string[]
    native_protocols?: string[] | null
    reasoning_efforts?: ReasoningEffort[]
    attached?: boolean
    command?: string | null
    image_input?: boolean
    instance?: string
    preset?: string | null
    setup_token?: string | null
    gpus?: string | null
    pid?: number | null
    device?: string
    loaded_ms?: number
    top_k?: number | null
    elapsed?: number
    stage?: 'preparing' | 'weights' | 'experts' | 'warmup' | 'checking'
    stage_percent?: number | null
    read_percent?: number | null
    expected_read_bytes?: number
    read_bytes?: number
    idle_seconds?: number
  }
  directory: string
  runtimes?: Record<string, string>
  runtime?: string
  os: string
  version: string
  error?: string
}
export type ReasoningEffort = 'none' | 'low' | 'medium' | 'high' | 'xhigh' | 'max'
export type ChatMessage = { role: 'user' | 'assistant' | 'system'; content: string }
export type Answer = {
  queued?: boolean
  text: string
  reasoning: string
  done: boolean
  tokens: number
  elapsed: number
  first_ms: number
  first_us?: number
  last_us?: number
  prompt?: number
  cached?: number
  finish: string
  error?: string
}
export type ServiceState = {
  enabled: boolean
  port: number | null
  busy: boolean
  active: number
  capacity: number
  hint: string | null
  rejected: number
  endpoints: string[]
}
export type Sample = {
  source: string
  status: number
  context: number | null
  protocol: string
  at: number
  model: string
  prompt: number
  cached: number
  tokens: number
  first_us: number
  decode_us: number
  elapsed_ms: number
  finish: string
}
export type Gpu = {
  sm?: number
  driver?: string
  index: string
  name: string
  util: number | null
  used: number | null
  total: number | null
  power: number | null
  temp: number | null
  clock?: number | null
  limit?: number | null
  fan?: number | null
  pci_bus?: string | null
  pcie_gen?: number | null
  pcie_width?: number | null
  pcie_max_gen?: number | null
  pcie_max_width?: number | null
  rx_mbps?: number | null
  tx_mbps?: number | null
}
export type NativeMetrics = {
  schema: 1
  instance: string
  engine: string
  model: string
  requests: {
    started: number
    active: number
    succeeded: number
    failed: number
    rejected: number
    queued: number | null
  }
  tokens: { input: number; cached: number; output: number }
  kv: { capacity_tokens: number | null; active_tokens: number | null; retained_tokens: number | null }
  speculative: { method: string; proposed: number | null; accepted: number | null }
  graph: { batch_replays: number | null; prefill_rows: number | null }
  batch: { last_decode: number | null }
  expert_cache: { hits: number | null; lookups: number | null }
  last: { first_us: number | null; decode_us: number | null; output: number | null }
}
export type Metrics = {
  native?: NativeMetrics | null
  native_at?: number | null
  at: number
  phase: 'prefill' | 'decode' | 'running' | null
  source: string | null
  hardware: {
    at: number
    processor?: string | null
    arch?: string
    threads?: number | null
    board?: string | null
    gpu_available?: boolean
    links?: { a: string; b: string; kind: string }[] | null
    cpu: number | null
    used: number | null
    total: number | null
    gpus: Gpu[]
  } | null
  engine: {
    model: string
    context: number
    metrics_schema?: number | null
    prefix_cache: boolean
    kv: { capacity: number; page_size: number; allocated_mib: number; used_tokens: number | null } | null
  } | null
  samples: Sample[]
  saved: boolean
}
export type AgentId = 'fastagent' | 'codex' | 'dsh' | 'opencode'
export type AgentTurn = { user: string; assistant: string }
export type AgentVersion = { version: string; installed: boolean }
export type AgentInfo = {
  enabled?: boolean
  can_install?: boolean
  id: AgentId
  name: string
  current: string | null
  versions: AgentVersion[]
}
export type TaskUsage = {
  calls: number
  failed: number
  prompt: number
  cached: number
  tokens: number
  elapsed_ms: number
}
export type AgentReport = {
  workspace?: string
  tools?: string[]
  thread?: string
  phase?: string
  usage?: TaskUsage | null
  id: string
  agent: AgentId
  version: string
  model: string
  kind: 'run' | 'install'
  title: string
  status: 'running' | 'cancelling' | 'cancelled' | 'done' | 'failed'
  started: number
  elapsed: number
  error: string | null
  tokens: number
}
export type AgentWeb = {
  agent?: 'fastagent' | 'dsh'
  busy?: boolean
  id: string
  version: string
  model: string
  path: string | null
}
export type AgentState = {
  fastplugin?: {
    managed?: MediaAgent
    status: 'disabled' | 'no_host' | 'no_agent' | 'upgrade' | 'invalid' | 'configured'
    catalog: { engine: string; name: string; model: string; capabilities: string[] }[]
  }
  browser_installed?: boolean
  workspaces?: string[] | null
  web?: AgentWeb | null
  webs?: AgentWeb[]
  surface_port?: number
  enabled: boolean
  agents: AgentInfo[]
  current: AgentReport | null
  history: AgentReport[]
}
type AgentChoice = { agent: AgentId; version: string }
export type ReleaseAction = 'check' | 'all' | 'install' | 'rollback' | 'pin' | 'unpin'
type Generation = { id: string; version: string; source: string; bundled?: boolean }
export type ReleaseState = {
  configured: boolean
  hub?: string
  portable?: 'stable' | 'preview' | null
  channel?: string
  expires?: number | null
  sequence?: number
  offline: boolean
  github?: string | null
  modelscope?: string | null
  busy: boolean
  error?: string
  job: string
  slots: {
    name: string
    failed?: string | null
    active: Generation | null
    previous: Generation | null
    pinned: boolean
    pending: boolean
  }[]
  result?: {
    origin?: string
    portable?: { name: string; version: string; newer: boolean; sha256: string; bytes: number }
    digest?: string
    slot?: string
    current?: boolean
    updated?: string[]
    restart?: boolean
    bytes?: number
    available?: (Generation & {
      slot: string
      current?: string
      failed?: boolean
      pinned: boolean
      name: string
      kind: string
      bytes: number
      sm: number
      libraries?: string[]
      runtime?: string[]
    })[]
    component?: string
  }
}
type Routes = {
  'release.state': [null, ReleaseState]
  'release.run': [{ action: ReleaseAction; id?: string; digest?: string }, ReleaseState]
  'api.state': [null, ServiceState]
  'api.configure': [{ enabled: boolean }, ServiceState]
  'api.rotate': [null, ServiceState]
  'api.key': [null, { key: string }]
  'bench.run': [{ id: string; instance?: string }, { id: string }]
  'agent.state': [null, AgentState]
  'agent.workspace.create': [{ name: string }, AgentState]
  'agent.web.open': [{ agent?: 'fastagent' | 'dsh'; version: string; model: string }, AgentWeb]
  'agent.web.close': [{ id: string }, AgentState]
  'agent.install': [AgentChoice, { id: string }]
  'agent.select': [AgentChoice, AgentState]
  'agent.run': [
    AgentChoice & {
      model: string
      prompt: string
      reasoning_effort?: ReasoningEffort
      history?: AgentTurn[]
      thread?: string
      workspace?: string
    },
    { id: string },
  ]
  'agent.cancel': [{ id: string }, AgentReport]
  'agent.read': [{ id: string }, AgentReport & { text: string }]
  'metrics.recent': [null, Metrics]
  'studio.state': [null, StudioState]
  'model.catalog': [null, { items: PublishedModel[] }]
  'media.sources': [null, { sources: MediaModel[] }]
  'media.plan': [{ id: string; options: MediaOptions; create?: boolean }, MediaPreview]
  'media.save': [{ id: string; options: MediaOptions; title?: string; create?: boolean }, StudioState]
  'media.start': [{ id: string }, StudioState]
  'media.stop': [{ id: string }, StudioState]
  'media.remove': [{ id: string }, StudioState]
  'workbench.generate': [WorkInput, Work]
  'workbench.move': [{ id: string; cursor: string; action: string }, Work]
  'workbench.release': [{ id: string; cursor: string }, Record<string, never>]
  'workbench.list': [null, { items: Work[]; world: ActiveWorld | null }]
  'workbench.cancel': [{ id: string }, Work]
  'workbench.remove': [{ id: string }, Record<string, never>]
  'workbench.read': [{ id: string; offset: number }, { size: number; data: string }]
  'node.doctor': [{ id: string } | null, Diagnostic | { checking: true }]
  'model.advice': [null, Advice]
  'model.recheck': [null, Advice]
  'setup.begin': [{ id: string; ticket: string } & SetupOptions, StudioState]
  'setup.cancel': [{ id: string }, StudioState]
  'storage.default': [{ id: string }, StudioState]
  'storage.browse': [ModelSelection, { folders: string[]; files: string[] }]
  'storage.places': [null, { roots: { id: string; path: string; registered: boolean }[] }]
  'storage.library': [ModelSelection & { create?: true }, StudioState]
  'storage.choose': [ModelSelection, ModelImport]
  'storage.remove': [{ id: string }, StudioState]
  'storage.detach': [{ id: string }, StudioState]
  'model.download': [{ id: string }, StudioState]
  'model.install': [{ id: string; revision: string } & InstallOptions, StudioState]
  'model.repair': [{ id: string; revision: string }, StudioState]
  'model.resume': [{ id: string }, StudioState]
  'model.cancel': [{ id: string }, StudioState]
  'model.prioritize': [{ id: string }, StudioState]
  'model.preflight': [{ id: string }, Preflight]
  'model.verify': [{ id: string }, StudioState]
  'model.remove': [{ id: string; revision: string; partial: boolean }, StudioState]
  'model.pause': [{ id: string }, StudioState]
  'preset.list': [{ id?: string }, PresetResult]
  'launch.parse': [{ id: string; text: string }, LaunchOptions | MediaOptions]
  'preset.save': [LaunchPreset & { replace?: boolean; previous?: string; instance?: string }, PresetResult]
  'preset.delete': [{ id: string; name: string }, PresetResult]
  'engine.plan': [{ id: string; options?: LaunchOptions; single?: boolean }, { plan_id: string }]
  'engine.plan.read': [{ id: string }, LaunchPreview | { status: 'planning' }]
  'engine.start': [
    { id: string; context: number } | ({ id: string; preset?: string } & PlanChoice),
    StudioState,
  ]
  'engine.stop': [{ id: string }, StudioState]
  'chat.send': [
    {
      id: string
      messages: ChatMessage[]
      temperature: number
      top_k?: number
      max_tokens: number
      reasoning_effort?: ReasoningEffort
    },
    { id: string },
  ]
  'chat.read': [{ id: string }, Answer]
  'chat.cancel': [{ id: string }, Answer]
  hello: [
    null,
    {
      mode: string
      live_execution: boolean
      providers: { id: string; api: number; action: Action; simulation: boolean }[]
    },
  ]
  'catalog.inspect': [null, Snapshot]
  'update.plan': [{ device: Device; selected: string[] }, Plan]
  'job.list': [null, Job[]]
  'job.submit': [{ key: string; action: Action }, Job]
  'job.cancel': [{ job_id: string }, Job]
  'approval.decide': [{ job_id: string; approval_id: string; allow: boolean }, Job]
  'events.list': [{ after: number }, { cursor: number; events: LogItem[] }]
}
type Reply<T> = { version: number; request_id: string; result: T; error?: string }
// Retrying the same wire format cannot fix a stale tab. Keep the page and unsaved edits intact.
const incompatible = new AbortController()
export const protocolMismatch = incompatible.signal
function mismatch(reason: string): never {
  incompatible.abort(new Error(reason + '，页面与服务可能不兼容。请刷新页面或更新客户端。'))
  throw protocolMismatch.reason
}

export async function call<K extends keyof Routes>(
  method: K,
  params: Routes[K][0],
  signal?: AbortSignal,
): Promise<Routes[K][1]> {
  protocolMismatch.throwIfAborted()
  signal?.throwIfAborted()
  const message = { version: 1, request_id: crypto.randomUUID(), method, params: params ?? {} }
  let reply: Reply<Routes[K][1]>
  if (isTauri()) reply = await invoke('rpc', { message })
  else {
    const route = method === 'workbench.generate' ? '/api/workbench' : method === 'chat.send' ? '/api/chat' : '/api/v1'
    const res = await fetch(route, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-FastLLM-Hub': '1' },
      body: JSON.stringify(message),
      signal,
    })
    if (!res.ok) {
      // Chromium can retain the response pipe until the unread body is released.
      try {
        await res.body?.cancel()
      } catch {
        // An aborted connection must not mask the original HTTP status.
      }
      if (res.status === 413) throw Error(method === 'workbench.generate' ? '图片过大，请换用小图。' : '对话过长，请缩短消息或新建对话。')
      if (res.status === 415) mismatch('服务拒绝了请求格式 (HTTP 415)')
      throw Error('HTTP ' + res.status)
    }
    reply = await res.json()
  }
  if (reply.version !== 1) mismatch('协议版本不匹配')
  if (reply.request_id !== message.request_id) throw Error('响应与请求不匹配')
  if (reply.error) throw Error(reply.error)
  return reply.result
}

type ChatFrame = Answer | { done: false; text: string; reasoning: string; queued: boolean }
type UpdateChat = (frame: ChatFrame, replace: boolean) => void
let connections = 0

async function webStream(id: string, update: UpdateChat) {
  const response = await fetch('/api/chat/stream', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-FastLLM-Hub': '1' },
    body: JSON.stringify({ version: 1, request_id: crypto.randomUUID(), method: 'chat.read', params: { id } }),
  })
  if (!response.ok || !response.body) {
    await response.body?.cancel()
    throw Error('无法订阅对话')
  }
  const reader = response.body.pipeThrough(new TextDecoderStream()).getReader()
  let pending = ''
  let first = true
  try {
    for (;;) {
      const { done, value } = await reader.read()
      if (done) throw Error('流式连接已断开')
      pending += value
      let end: number
      while ((end = pending.indexOf('\n')) >= 0) {
        const frame = JSON.parse(pending.slice(0, end)) as ChatFrame
        pending = pending.slice(end + 1)
        if (frame.done) return frame
        // The initial frame includes all content before the subscription.
        update(frame, first)
        first = false
      }
    }
  } finally {
    await reader.cancel().catch(() => {})
    reader.releaseLock()
  }
}

export async function watchChat(id: string, update: UpdateChat): Promise<Answer> {
  if (isTauri()) {
    return new Promise<Answer>((resolve, reject) => {
      const events = new Channel<ChatFrame>()
      events.onmessage = (frame) => {
        if (frame.done) resolve(frame)
        else update(frame, false)
      }
      invoke('chat_stream', { id, events }).catch(reject)
    })
  }
  // Leave HTTP/1.1 connections available for navigation and cancellation.
  let attempts = 0
  for (;;) {
    if (connections < 3 && attempts < 2) {
      connections++
      try {
        return await webStream(id, update)
      } catch {
        // Recover the original job. Never submit the prompt twice.
        attempts++
      } finally {
        connections--
      }
    }
    const snapshot = await call('chat.read', { id })
    if (snapshot.done) return snapshot
    update(snapshot, true)
    await new Promise((resolve) => setTimeout(resolve, document.hidden ? 1500 : 250))
  }
}


// Only for idempotent reads. A numeric result schedules the next read, void finishes it.
export function pollVisible<T>(
  read: (signal: AbortSignal) => Promise<T>,
  apply: (value: T) => number | void,
  fail: (error: unknown) => false | void,
  desktopStartup = false,
) {
  let timer: ReturnType<typeof setTimeout> | undefined
  let pending: AbortController | undefined
  let stopped = false
  let backoff = 4000
  function stop() {
    stopped = true
    clearTimeout(timer)
    pending?.abort()
    document.removeEventListener('visibilitychange', visibility)
    protocolMismatch.removeEventListener('abort', stop)
  }
  function visibility() {
    clearTimeout(timer)
    if (document.hidden) pending?.abort()
    else if (!pending) void tick()
  }
  async function tick(startup = false) {
    if (stopped || pending || (document.hidden && !startup)) return
    const request = new AbortController()
    pending = request
    // A quick hide/show can return before the cancelled read settles. Refresh immediately then.
    let delay: number | void = 0
    try {
      const value = await read(request.signal)
      if (!request.signal.aborted) {
        delay = apply(value)
        backoff = 4000
      }
    } catch (error) {
      if (!request.signal.aborted) {
        // Cancel siblings if a group of parallel reads failed partway through.
        request.abort()
        if (fail(error) === false) return stop()
        delay = backoff
        backoff = Math.min(60000, backoff * 2)
      }
    } finally {
      pending = undefined
    }
    if (stopped || document.hidden) return
    if (delay == null) stop()
    else timer = setTimeout(tick, delay)
  }
  if (protocolMismatch.aborted) return stop
  protocolMismatch.addEventListener('abort', stop)
  document.addEventListener('visibilitychange', visibility)
  // The desktop startup probe creates a hidden WebView. Allow its initial read only.
  void tick(desktopStartup && isTauri())
  return stop
}
