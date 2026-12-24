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
  id: string
  name: string
  file: string
  repo: string
  size: number
  quant: string
  intro: string
  status: 'installed' | 'available' | 'downloading' | 'paused' | 'pausing' | 'verifying' | 'invalid'
  bytes: number
  speed?: number
  error?: string
  engine: string
  supported: boolean
  local?: boolean
}
export type LaunchOptions = {
  engine?: 'auto' | 'fastq4' | 'fastnano' | 'fastdsv41' | 'fastmuse'
  devices?: number[]
  gpu_mib?: number
  host_mib?: number
  profile?: 'auto' | 'chat' | 'agent' | 'api' | 'long'
  context?: number
  concurrency?: number
  speculative?: 'auto' | 'off' | 'mtp' | 'dflash2' | 'dspark'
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
      threshold?: boolean
    }
    sm: number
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
export type StudioState = {
  models: LocalModel[]
  engine: {
    status: 'idle' | 'loading' | 'ready' | 'stopping'
    id?: string
    context?: number
    concurrency?: number
    prefix_cache?: boolean
    plan?: LaunchPlan
    options?: LaunchOptions
    protocols?: string[]
    pid?: number
    device?: string
    loaded_ms?: number
    elapsed?: number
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
type Gpu = {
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
export type AgentId = 'codex' | 'dsh' | 'opencode'
export type AgentTurn = { user: string; assistant: string }
export type AgentVersion = { version: string; installed: boolean }
export type AgentInfo = { id: AgentId; name: string; current: string | null; versions: AgentVersion[] }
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
export type HarnessWeb = { id: string; version: string; model: string; path: string | null }
export type AgentState = {
  workspaces?: string[] | null
  web?: HarnessWeb | null
  surface_port?: number
  enabled: boolean
  agents: AgentInfo[]
  current: AgentReport | null
  history: AgentReport[]
}
type AgentChoice = { agent: AgentId; version: string }
type Routes = {
  'api.state': [null, ServiceState]
  'api.configure': [{ enabled: boolean }, ServiceState]
  'api.rotate': [null, ServiceState]
  'api.key': [null, { key: string }]
  'bench.run': [{ id: string }, { id: string }]
  'agent.state': [null, AgentState]
  'agent.workspace.create': [{ name: string }, AgentState]
  'agent.web.open': [{ version: string; model: string }, HarnessWeb]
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
  'model.download': [{ id: string }, StudioState]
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
export async function call<K extends keyof Routes>(method: K, params: Routes[K][0]): Promise<Routes[K][1]> {
  const message = { version: 1, request_id: crypto.randomUUID(), method, params: params ?? {} }
  let reply: Reply<Routes[K][1]>
  if (isTauri()) reply = await invoke('rpc', { message })
  else {
    const res = await fetch('/api/v1', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-FastLLM-Hub': '1' },
      body: JSON.stringify(message),
    })
    if (res.status === 413) throw Error('对话过长，请缩短消息或新建对话。')
    if (!res.ok) throw Error('HTTP ' + res.status)
    reply = await res.json()
  }
  if (reply.request_id !== message.request_id || reply.version !== 1) throw Error('协议不匹配')
  if (reply.error) throw Error(reply.error)
  return reply.result
}
