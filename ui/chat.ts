import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { call, watchChat, type Answer, type ChatMessage, type LocalModel, type ReasoningEffort } from './api'

export type Turn = ChatMessage & { model?: string; output?: Answer }
export type Conversation = { id: string; title: string; turns: Turn[]; updated: number }
export const chatDefaults = {
  temperature: 0.65,
  max_tokens: 16384,
  system: '',
  efforts: {} as Record<string, ReasoningEffort | undefined>,
  version: 2,
}
export function loadSettings(saved: typeof chatDefaults) {
  // Earlier clients persisted the old default even without user interaction.
  const max_tokens = !saved.version && saved.max_tokens === 768 ? chatDefaults.max_tokens : saved.max_tokens
  return { ...chatDefaults, ...saved, max_tokens: max_tokens || chatDefaults.max_tokens, version: 2 }
}

export type ChatJob = { key: string; queued: boolean; reply: Reply }

// Spread a speculative burst over at most a few frames, never a long
// typewriter queue. Keep surrogate pairs intact when slicing a UTF-16 string.
function advance(previous: string, full: string) {
  const remaining = full.length - previous.length
  if (remaining <= 1 || remaining > 96) return full
  let next = previous.length + Math.ceil(remaining / 2)
  if (full.charCodeAt(next) >= 0xdc00 && full.charCodeAt(next) <= 0xdfff) next++
  return full.slice(0, next)
}

// Only the visible reply subscribes. Background tokens never rebuild the
// conversation list or interrupt typing in a different thread.
class Reply {
  private listener?: () => void
  private frame = 0
  private value = { text: '', reasoning: '' }
  private target = this.value
  get = () => this.value
  latest = () => this.target
  private paint = () => {
    this.frame = 0
    const { text, reasoning } = this.target
    this.value = { text: advance(this.value.text, text), reasoning: advance(this.value.reasoning, reasoning) }
    this.listener?.()
    if (this.listener && (this.value.text !== text || this.value.reasoning !== reasoning))
      this.frame = requestAnimationFrame(this.paint)
  }
  subscribe = (notify: () => void) => {
    this.listener = notify
    return () => {
      this.listener = undefined
      cancelAnimationFrame(this.frame)
      this.frame = 0
      this.value = this.target
    }
  }
  append(text: string, reasoning: string, replace: boolean) {
    if (!replace && !text && !reasoning) return
    this.target = replace
      ? { text, reasoning }
      : { text: this.target.text + text, reasoning: this.target.reasoning + reasoning }
    if (!this.listener) this.value = this.target
    else if (!this.frame) this.frame = requestAnimationFrame(this.paint)
  }
}

export function useReply(reply: Reply) {
  return useSyncExternalStore(reply.subscribe, reply.get)
}

function requestMessages(previous: Turn[], row: Turn, system: string) {
  const messages: ChatMessage[] = [row]
  const encoder = new TextEncoder()
  let remaining = 960 * 1024 - encoder.encode(JSON.stringify([system, row])).length
  for (const { role, content } of previous.slice(-40).reverse()) {
    if (!content.trim()) continue
    remaining -= encoder.encode(JSON.stringify({ role, content })).length + 1
    if (remaining < 0) break
    messages.unshift({ role, content })
  }
  if (system) messages.unshift({ role: 'system', content: system })
  return messages
}

export function useChats(load: () => Conversation[], warn: (message: string) => void) {
  const [conversations, store] = useState(load)
  const [current, select] = useState('')
  const [drafts, edit] = useState<Record<string, string>>({})
  const [jobs, setJobs] = useState<Record<string, ChatJob>>({})
  const running = useRef(new Set<string>())
  const chat = conversations.find((c) => c.id === current)
  const draft = drafts[current] ?? ''
  function write(value: string) {
    edit((all) => ({ ...all, [current]: value }))
  }
  useEffect(() => {
    try {
      const completed = conversations.flatMap((c) => {
        if (!running.current.has(c.id)) return [c]
        return c.turns.length > 2 ? [{ ...c, turns: c.turns.slice(0, -2) }] : []
      })
      localStorage.setItem('fastllm-hub.chats', JSON.stringify(completed))
    } catch {
      warn('本地存储空间不足，本次对话尚未保存。')
    }
  }, [conversations, warn])

  function remove(id: string) {
    if (running.current.has(id)) return
    store((cs) => cs.filter((c) => c.id !== id))
    edit((all) => {
      const next = { ...all }
      delete next[id]
      return next
    })
    if (current === id) select('')
  }

  async function send(model: LocalModel, settings: typeof chatDefaults, retry: boolean, effort?: ReasoningEffort) {
    const turns = chat?.turns ?? []
    const text = retry ? turns.at(-2)?.content : draft.trim()
    if (!text || running.current.has(current)) return
    const base = retry ? turns.slice(0, -2) : turns
    const row: Turn = { role: 'user', content: text }
    const id = chat?.id ?? crypto.randomUUID()
    const title = chat?.title ?? text.slice(0, 36)
    const reply = new Reply()
    const pending: ChatJob = { key: '', queued: false, reply }
    running.current.add(id)
    select(id)
    if (!retry) write('')
    setJobs((jobs) => ({ ...jobs, [id]: pending }))
    const placeholder: Turn = { role: 'assistant', content: '', model: model.name }
    const entry = { id, title, updated: Date.now(), turns: [...base, row, placeholder] }
    store((old) => [entry, ...old.filter((c) => c.id !== id)])
    function finish(answer: Answer) {
      const last = { ...placeholder, content: answer.text, output: { ...answer, text: '' } }
      store((old) => old.map((c) => c.id === id ? { ...c, turns: [...base, row, last] } : c))
    }
    try {
      const job = await call('chat.send', {
        id: model.id,
        messages: requestMessages(base, row, settings.system.trim()),
        temperature: settings.temperature,
        max_tokens: settings.max_tokens,
        reasoning_effort: effort,
      })
      let queued = false
      setJobs((jobs) => ({ ...jobs, [id]: { ...pending, key: job.id } }))
      const answer = await watchChat(job.id, (frame, replace) => {
        if (!!frame.queued !== queued) {
          queued = !!frame.queued
          const state = { key: job.id, queued, reply }
          setJobs((jobs) => ({ ...jobs, [id]: state }))
        }
        reply.append(frame.text, frame.reasoning, replace)
      })
      finish(answer)
    } catch (e) {
      finish({ ...reply.latest(), done: true, tokens: 0, elapsed: 0, first_ms: 0, finish: '',
        error: String(e).replace(/^Error: /, '') })
    } finally {
      running.current.delete(id)
      setJobs((jobs) => {
        const left = { ...jobs }
        delete left[id]
        return left
      })
    }
  }

  return { conversations, chat, current, select, draft, write, jobs, send, remove }
}
