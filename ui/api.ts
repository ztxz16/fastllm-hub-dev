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
}
export type StudioState = {
  models: LocalModel[]
  engine: {
    status: 'idle' | 'loading' | 'ready' | 'stopping'
    id?: string
    context?: number
    pid?: number
    device?: string
    loaded_ms?: number
    elapsed?: number
  }
  directory: string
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
export type Sample = {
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
export type Metrics = { at: number; phase: 'prefill' | 'decode' | null; samples: Sample[]; saved: boolean }
type Routes = {
  'metrics.recent': [null, Metrics]
  'studio.state': [null, StudioState]
  'model.download': [{ id: string }, StudioState]
  'model.pause': [{ id: string }, StudioState]
  'engine.start': [{ id: string; context: number }, StudioState]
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
