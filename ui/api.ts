import { invoke, isTauri } from '@tauri-apps/api/core'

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
  reuse?: { bytes: number; files: number; links: Record<string, number> }
  storage?: string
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
  precision?: 'auto' | 'w4a4' | 'w4a8' | 'fp8'
  parallel?: 'auto' | 'tp' | 'pp'
  engram?: 'auto' | 'mmap' | 'cpu'
  chunk?: number
  threads?: number
  resident?: number
}
export type LaunchPreset = { id: string; name: string; options: LaunchOptions }
export type Preflight = {
  limits?: Partial<Record<'context' | 'concurrency' | 'chunk' | 'threads' | 'draft_tokens', number>> | null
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
  threshold: string
  mode: 'gpu' | 'hybrid'
  memory: string
  kv: string
  precision: string
  parallel: string
  chunk: number
  resident: number
  estimate_mib: Record<
    'fixed' | 'expert_cache' | 'kv' | 'workspace' | 'graphs' | 'draft' | 'steady' | 'peak' | 'host',
    number
  >
}
export type LaunchPreview = {
  status: 'ready'
  plan_id: string
  engine: string
  max_context: number
  draft_limit: number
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
  commands: string[]
}
export type StorageLocation = {
  id: string
  path: string
  default: boolean
  online: boolean
  volume: number
  reserved: number
  used: number
  free_bytes?: number | null
}
export type ScanItem = {
  key: string
  id: string
  name: string
  engine: string
  quant: string
  path: string
  size: number
  conflict: boolean
  draft: boolean
}
export type InstallOptions = { storage?: string; draft_revision?: string }
export type SetupOptions = InstallOptions & {
  shared?: {
    revision?: string
    options: LaunchOptions
    mode: string
    draft: number
    peak: number
    host: number
  }
}
export type Fit = {
  capacity?: Preflight
  full_gpu_mib?: number
  level: 'gpu' | 'hybrid' | 'review' | 'blocked'
  reason: string
  host_mib?: number
  package?: {
    id: string
    version: string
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
export type StudioState = {
  node_port?: number | null
  guided?: boolean
  setup?: {
    id: string
    shared?: boolean
    token: string
    stage: 'installing' | 'checking' | 'downloading' | 'planning' | 'failed'
    error?: string
  } | null
  local_storage?: boolean
  locations?: StorageLocation[]
  drafts?: LocalModel[]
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
    attached?: boolean
    command?: string | null
    image_input?: boolean
    instance?: string
    setup_token?: string | null
    gpus?: string | null
    pid?: number | null
    device?: string
    loaded_ms?: number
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
export type ChatMessage = { role: 'user' | 'assistant' | 'system'; content: string }
export type Answer = {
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
    status: 'disabled' | 'no_host' | 'no_agent' | 'upgrade' | 'invalid' | 'configured'
    catalog: { engine: string; name: string; model: string; capabilities: string[] }[]
  }
  browser_installed?: boolean
  workspaces?: string[] | null
  web?: AgentWeb | null
  surface_port?: number
  enabled: boolean
  agents: AgentInfo[]
  current: AgentReport | null
  history: AgentReport[]
}
type AgentChoice = { agent: AgentId; version: string }
export type ReleaseAction = 'check' | 'install' | 'rollback' | 'pin' | 'unpin'
type Generation = { id: string; version: string; source: string }
export type ReleaseState = {
  configured: boolean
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
    active: Generation | null
    previous: Generation | null
    pinned: boolean
    pending: boolean
  }[]
  result?: {
    origin?: string
    available?: (Generation & {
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
  'release.run': [{ action: ReleaseAction; id?: string }, ReleaseState]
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
  'node.doctor': [{ id: string } | null, Diagnostic | { checking: true }]
  'model.advice': [null, Advice]
  'model.recheck': [null, Advice]
  'setup.begin': [{ id: string; ticket: string } & SetupOptions, StudioState]
  'setup.cancel': [{ id: string }, StudioState]
  'storage.default': [{ id: string }, StudioState]
  'storage.import': [{ id: string }, StudioState]
  'storage.remove': [{ id: string }, StudioState]
  'storage.detach': [{ id: string }, StudioState]
  'storage.scan': [{ id: string }, { scanning: true }]
  'storage.results': [{ id: string }, { scanning: true } | { scanning: false; items: ScanItem[] }]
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
  'preset.save': [LaunchPreset & { replace?: boolean }, PresetResult]
  'preset.delete': [{ id: string; name: string }, PresetResult]
  'engine.plan': [{ id: string; options?: LaunchOptions }, { plan_id: string }]
  'engine.plan.read': [{ id: string }, LaunchPreview | { status: 'planning' }]
  'engine.start': [{ id: string; context: number } | ({ id: string } & PlanChoice), StudioState]
  'engine.stop': [{ id: string }, StudioState]
  'chat.send': [
    { id: string; messages: ChatMessage[]; temperature: number; max_tokens: number },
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
    const res = await fetch('/api/v1', {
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
      if (res.status === 413) throw Error('对话过长，请缩短消息或新建对话。')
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
