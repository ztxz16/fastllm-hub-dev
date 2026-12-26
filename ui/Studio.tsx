import { lazy, Suspense, useEffect, useState, useRef, type ReactNode } from 'react'
import Markdown from 'react-markdown'
import gfm from 'remark-gfm'
import {
  ArrowUp,
  Server,
  Check,
  ChevronDown,
  CircleAlert,
  Copy,
  Cpu,
  Download,
  ExternalLink,
  FolderOpen,
  Gauge,
  ChartNoAxesCombined,
  HardDrive,
  LoaderCircle,
  MessageSquare,
  MessageSquarePlus,
  PanelLeft,
  Pause,
  Play,
  RefreshCcw,
  Search,
  Settings2,
  Square,
  Trash2,
  X,
  Languages,
  CodeXml,
  PenLine,
  Monitor,
  Box,
  ListFilter,
  Blocks,
  ArrowRight,
  FileDown,
  CheckCheck,
  RotateCw,
} from 'lucide-react'
import {
  call,
  pollVisible,
  type StudioState,
  type LocalModel,
  type Answer,
  type ChatMessage,
  type PlanChoice,
} from './api'
import { agentRoute } from './agentThreads'
import { modelLabel } from './metrics'
import type { SharedLaunch } from './share'
import './studio.css'

const LaunchPanel = lazy(async () => ({ default: (await import('./Launch')).LaunchPanel }))
const ShareImport = lazy(async () => ({ default: (await import('./ShareImport')).ShareImport }))
const Dashboard = lazy(async () => ({ default: (await import('./Dashboard')).Dashboard }))
const ModelFit = lazy(async () => ({ default: (await import('./ModelFit')).ModelFit }))
const Agents = lazy(async () => ({ default: (await import('./Agents')).Agents }))
const AgentHome = lazy(async () => ({ default: (await import('./Agents')).AgentHome }))
const UpdateCenter = lazy(async () => ({ default: (await import('./Agents')).UpdateCenter }))
const ApiService = lazy(async () => ({ default: (await import('./ApiService')).ApiService }))
type Page = 'chat' | 'library' | 'runtime' | 'dashboard' | 'agents' | 'api'
type Turn = ChatMessage & { model?: string; output?: Answer }
type Conversation = { id: string; title: string; turns: Turn[]; updated: number }
const format = (n: number) =>
  n > 1073741824 ? (n / 1073741824).toFixed(2) + ' GiB' : (n / 1048576).toFixed(n > 10485760 ? 0 : 1) + ' MiB'
const duration = (ms: number) => (ms < 1000 ? Math.round(ms) + ' ms' : (ms / 1000).toFixed(1) + ' 秒')
function StartupProgress({ engine, name }: { engine: StudioState['engine']; name: string }) {
  const stopping = engine.status === 'stopping'
  const stage = engine.stage ?? 'preparing'
  const phase = stopping ? '正在取消启动' : {
    preparing: '初始化引擎',
    weights: '加载模型',
    experts: '注册专家权重',
    warmup: '预热与准备推理',
    checking: '检查推理服务',
  }[stage]
  const percent = stopping ? undefined : (engine.stage_percent ?? engine.read_percent ?? undefined)
  const estimated = percent != null && engine.stage_percent == null
  const idle = engine.idle_seconds ?? 0
  return (
    <div className="fh-startup">
      <div className="fh-startup-line">
        <strong>{phase}</strong>
        <span>{name}</span>
        {percent != null && <b>{estimated ? '读取参考 ' : '本阶段 '}{percent}%</b>}
        <span>{duration(engine.elapsed ?? 0)}</span>
      </div>
      <progress aria-label={estimated ? '进程读取量相对预计读取量' : phase} value={percent} max={100} />
      <small>
        {engine.read_bytes ? '进程已读取 ' + format(engine.read_bytes) : '等待引擎响应'}
        {estimated && engine.expected_read_bytes ? ' · 预计读取 ' + format(engine.expected_read_bytes) : ''}
        {idle >= 60 && !stopping ? ' · ' + idle + ' 秒未检测到新进展' : estimated ? ' · 读取比例仅供参考' : ''}
      </small>
    </div>
  )
}
const delay = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms))
const promptIdeas = [
  {
    icon: PenLine,
    title: '润色文字',
    text: '帮我把这句话改得更简洁自然：“我们正在努力地推进这个项目的相关工作。”',
  },
  { icon: CodeXml, title: '编写代码', text: '用 C++ 写一个判断回文字符串的函数，给出一个测试用例。' },
  {
    icon: Languages,
    title: '中英翻译',
    text: '把这句话翻译成自然的英文：“慢慢来，比较快。”并解释你的译法。',
  },
]
function read<T>(key: string, fallback: T): T {
  try {
    return JSON.parse(localStorage.getItem('fastllm-hub.' + key) ?? 'null') ?? fallback
  } catch {
    return fallback
  }
}
function Logo({ small = false }: { small?: boolean }) {
  return (
    <svg className={small ? 'fh-logo mini' : 'fh-logo'} viewBox="0 0 40 40" aria-hidden="true">
      <rect x="0" y="0" width="40" height="40" rx="12" fill="#006657" />
      <path d="M7 14 20 7l13 7-13 7z" fill="#fff" />
      <path d="m7 20 4-2 9 5 9-5 4 2-13 7z" fill="#97f1ce" />
      <path d="m7 26 4-2 9 5 9-5 4 2-13 7z" fill="#51c5a3" />
    </svg>
  )
}
function Wave() {
  return (
    <svg viewBox="0 0 240 116" aria-hidden="true" className="fh-wave">
      <defs>
        <linearGradient id="ocean">
          <stop stopColor="#218B89" />
          <stop offset=".47" stopColor="#0b836f" />
          <stop offset="1" stopColor="#54cda4" />
        </linearGradient>
      </defs>
      {Array.from({ length: 33 }, (_, i) => {
        const a = i / 32
        return (
          <path
            key={i}
            d={`M 10 ${71 - a * 27} C 67 ${85 - 85 * a} 68 ${-39 + a * 166} 123 ${47 + a * 20} S 174 ${148 - a * 170} 230 ${48 + 18 * a}`}
            fill="none"
            stroke="url(#ocean)"
            strokeWidth="1.05"
            opacity={0.48 + 0.4 * a}
          />
        )
      })}
    </svg>
  )
}
function CopyText({ text }: { text: string }) {
  const [state, set] = useState('')
  return (
    <button
      title="复制"
      aria-label="复制"
      className="fh-icon"
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(text)
          set('已复制')
        } catch {
          set('请手动复制')
        }
        setTimeout(() => set(''), 1700)
      }}
    >
      {state ? (
        <>
          <Check />
          {state}
        </>
      ) : (
        <Copy />
      )}
    </button>
  )
}
function ModelMark() {
  return (
    <svg className="fh-mark" viewBox="0 0 40 40" aria-hidden="true">
      {[0, 120, 240].map((d) => (
        <path
          key={d}
          transform={'rotate(' + d + ' 20 20)'}
          d="M10 24 5 15h10L20 6l6 10-4 6-3-5H9l4 7Z"
          fill="currentColor"
        />
      ))}
    </svg>
  )
}
function Modal({ title, close, children }: { title: string; close: () => void; children: ReactNode }) {
  useEffect(() => {
    function escape(e: KeyboardEvent) {
      if (e.key === 'Escape') close()
    }
    document.addEventListener('keydown', escape)
    return () => document.removeEventListener('keydown', escape)
  }, [close])
  return (
    <div
      className="fh-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) close()
      }}
    >
      <div className="fh-modal" role="dialog" aria-modal="true" aria-label={title}>
        <div className="fh-row">
          <h2>{title}</h2>
          <button aria-label="关闭" className="fh-icon" onClick={close}>
            <X />
          </button>
        </div>
        {children}
      </div>
    </div>
  )
}
function activeDownload(m: LocalModel) {
  return ['downloading', 'verifying', 'pausing'].includes(m.status)
}
function ChatTurn({ turn, inflight, retry }: { turn: Turn; inflight: boolean; retry?: () => void }) {
  const a = turn.output
  if (turn.role === 'user')
    return (
      <div className="fh-user">
        <div>{turn.content}</div>
      </div>
    )
  return (
    <div className="fh-reply">
      <div className="fh-author">
        <Logo small />
        {turn.model}
        {inflight && <span className="fh-muted">生成中</span>}
      </div>
      {a?.reasoning && (
        <details className="fh-reason">
          <summary>思考过程</summary>
          {a.reasoning}
        </details>
      )}
      <div className="fh-markdown">
        <Markdown
          remarkPlugins={[gfm]}
          components={{
            img: ({ alt }) => <span>{alt}</span>,
            a: ({ href, children }) =>
              href?.startsWith('https://') ? (
                <a href={href} rel="noreferrer" target="_blank">
                  {children}
                </a>
              ) : (
                <span>{children}</span>
              ),
          }}
        >
          {turn.content}
        </Markdown>
        {inflight && !turn.content && (
          <div className="fh-typing">
            <i />
            <i />
            <i />
          </div>
        )}
      </div>
      {!inflight && (
        <div className="fh-controls">
          {turn.content && <CopyText text={turn.content} />}
          {retry && (
            <button className="fh-icon" title="重新生成" aria-label="重新生成" onClick={retry}>
              <RefreshCcw />
            </button>
          )}
          {a && (
            <small>
              {a.finish === 'cancelled' ? '已停止 · ' : a.finish === 'length' ? '已达输出上限 · ' : ''}
              {a.tokens > 0 ? a.tokens + ' tokens · ' : ''}
              {duration(a.elapsed)}
              {a.first_us && a.last_us && a.tokens > 1 && a.last_us > a.first_us
                ? ' · ' + (((a.tokens - 1) * 1e6) / (a.last_us - a.first_us)).toFixed(1) + ' tok/s'
                : ''}
              {a.first_us ? ' · 首字 ' + duration(a.first_us / 1000) : ''}
            </small>
          )}
        </div>
      )}
      {a?.error && <div className="fh-error">{a.error}</div>}
    </div>
  )
}
export function Studio({ blocked }: { blocked: boolean }) {
  const [page, setPage] = useState<Page>(
    agentRoute() || location.hash === '#agents'
      ? 'agents'
      : location.hash === '#api'
        ? 'api'
        : location.hash === '#dashboard'
          ? 'dashboard'
          : 'chat',
  )
  const [info, setInfo] = useState<StudioState>()
  const [connected, setOnline] = useState(true)
  const online = connected && !blocked
  const [chosen, choose] = useState('')
  const [drawer, showDrawer] = useState(false)
  const [collapse, setCollapse] = useState(false)
  const [panel, setPanel] = useState<'models' | 'options' | 'delete' | 'switch' | 'import' | null>(null)
  const [shareText, setShareText] = useState('')
  const [shared, setShared] = useState<SharedLaunch>()
  const [target, setTarget] = useState<LocalModel>()
  const [deleteId, setDeleteId] = useState('')
  const [query, search] = useState('')
  const [filter, restrict] = useState<'all' | 'local' | 'download'>('all')
  const [pending, lock] = useState(false)
  const [error, alert] = useState('')
  const [draft, write] = useState('')
  const [route, routeTo] = useState(agentRoute)
  useEffect(() => {
    const sync = () => {
      const agent = agentRoute()
      routeTo(agent)
      setPage(
        agent || location.hash === '#agents'
          ? 'agents'
          : location.hash === '#api'
            ? 'api'
            : location.hash === '#dashboard'
              ? 'dashboard'
              : 'chat',
      )
      showDrawer(false)
      setPanel(null)
    }
    window.addEventListener('hashchange', sync)
    return () => window.removeEventListener('hashchange', sync)
  }, [])
  const [conversations, store] = useState<Conversation[]>(() => read('chats', []))
  const [current, select] = useState('')
  const [busy, generate] = useState(false)
  const [key, setKey] = useState('')
  const [settings, configure] = useState(() =>
    read('options', { temperature: 0.65, max_tokens: 768, system: '' }),
  )
  const input = useRef<HTMLTextAreaElement>(null)
  const feed = useRef<HTMLDivElement>(null)
  const pin = useRef(true)
  const seq = useRef(0)
  const list = info?.models ?? [],
    engine = info?.engine
  const active = list.find((m) => m.id === engine?.id)
  const installed = list.filter((m) => m.status === 'installed')
  const download = list.find(activeDownload)
  const model =
    list.find((m) => m.id === chosen) ??
    active ??
    installed.find((m) => m.supported) ??
    installed[0] ??
    list[0]
  const ready = engine?.status === 'ready',
    loading = engine?.status === 'loading' || engine?.status === 'stopping'
  const canChat =
    online && ready && active?.id === model?.id && (engine?.protocols?.includes('chat/completions') ?? true)
  const chat = conversations.find((c) => c.id === current)
  const turns = chat?.turns ?? []
  const filtered = list.filter(
    (m) =>
      (filter === 'all' ||
        (filter === 'local' ? m.status === 'installed' : activeDownload(m) || m.status === 'paused')) &&
      (m.engine + ' ' + m.name + ' ' + m.file + ' ' + m.quant).toLowerCase().includes(query.toLowerCase()),
  )
  function go(p: Page) {
    setPage(p)
    if (route || location.protocol.startsWith('http')) {
      const hash = p === 'agents' ? '#agents' : p === 'dashboard' ? '#dashboard' : p === 'api' ? '#api' : ''
      if (location.hash !== hash) {
        if (route) history.pushState(null, '', hash || location.pathname + location.search)
        else history.replaceState(null, '', hash || location.pathname + location.search)
      }
    }
    routeTo(null)
    showDrawer(false)
    setPanel(null)
    alert('')
  }
  function newChat() {
    if (busy) return
    select('')
    write('')
    pin.current = true
    go('chat')
    setTimeout(() => input.current?.focus(), 50)
  }
  function configureLaunch(m: LocalModel, preset?: SharedLaunch) {
    setShared(preset)
    setTarget(m)
    setPanel('switch')
  }
  function openModel(m: LocalModel) {
    if (active && active.id !== m.id) {
      configureLaunch(m)
      return
    }
    choose(m.id)
    go('chat')
  }
  useEffect(() => {
    let id: number
    return pollVisible(
      (signal) => {
        id = ++seq.current
        return call('studio.state', null, signal)
      },
      (s) => {
        if (seq.current !== id) return 2000
        setInfo(s)
        setOnline(true)
        return s.models.some(activeDownload) || s.engine.status === 'loading' ? 450 : 2000
      },
      () => {
        if (seq.current === id) setOnline(false)
      },
      true,
    )
  }, [])
  useEffect(() => {
    try {
      localStorage.setItem('fastllm-hub.options', JSON.stringify(settings))
    } catch {
      alert('设置无法保存到当前浏览器。')
    }
  }, [settings])
  useEffect(() => {
    if (!busy)
      try {
        localStorage.setItem('fastllm-hub.chats', JSON.stringify(conversations))
      } catch {
        alert('本地存储空间不足，本次对话尚未保存。')
      }
  }, [conversations, busy])
  useEffect(() => {
    if (pin.current && feed.current) feed.current.scrollTop = feed.current.scrollHeight
  }, [chat, page])
  useEffect(() => {
    const box = input.current
    if (box) {
      box.style.height = 'auto'
      box.style.height = Math.min(165, box.scrollHeight) + 'px'
    }
  }, [draft, page, chat?.id])
  async function control(
    method: 'engine.start' | 'engine.stop' | 'model.download' | 'model.pause' | 'model.verify' | 'switch',
    m: LocalModel,
    selection?: PlanChoice,
  ) {
    if (pending) return
    lock(true)
    alert('')
    setPanel(null)
    ++seq.current
    try {
      if (method === 'switch') {
        if (!active || busy || !ready) return
        const stopped = await call('engine.stop', { id: active.id })
        setInfo(stopped)
        method = 'engine.start'
      }
      const s =
        method === 'engine.start'
          ? await call(method, selection ? { id: m.id, ...selection } : { id: m.id, context: 16384 })
          : await call(method, { id: m.id })
      ++seq.current
      setInfo(s)
      setOnline(true)
      if (method === 'engine.start') choose(m.id)
    } catch (e) {
      alert(String(e).replace(/^Error: /, ''))
    } finally {
      lock(false)
    }
  }
  const [removeModel, askRemove] = useState<LocalModel>()
  const [downloadCheck, checkDownload] = useState<{ model: LocalModel; warning?: string }>()
  useEffect(() => {
    if (!downloadCheck || downloadCheck.warning) return
    const { model } = downloadCheck
    const warn = (warning: string) => checkDownload({ model, warning })
    return pollVisible(
      (signal) => call('model.preflight', { id: model.id }, signal),
      (v) => {
        if (v.checking) return 350
        if (v.warning) return warn(v.warning)
        checkDownload(undefined)
        void control('model.download', model)
      },
      (e) => {
        warn('暂时无法确认运行环境。' + String(e))
        return false
      },
    )
  }, [downloadCheck])
  async function removeWeight(m: LocalModel) {
    if (pending || !m.revision) return
    lock(true)
    try {
      const state = await call('model.remove', {
        id: m.id,
        revision: m.revision,
        partial: m.status === 'paused',
      })
      ++seq.current
      setInfo(state)
      alert('')
    } catch (e) {
      alert(String(e))
    } finally {
      askRemove(undefined)
      lock(false)
    }
  }
  function modelAction(m: LocalModel) {
    if (m.id === engine?.id)
      return (
        <button
          disabled={pending || busy || engine.status === 'stopping'}
          className="fh-btn"
          onClick={() => control('engine.stop', m)}
        >
          {loading ? <LoaderCircle className="fh-spin" /> : <Square />}
          {loading ? '取消启动' : engine.attached ? '断开连接' : '停止模型'}
        </button>
      )
    if (m.status === 'installed')
      return (
        <button
          disabled={pending || loading || busy || !m.supported || !online}
          title={!m.supported ? '请配置推理引擎' : ''}
          className="fh-btn primary"
          onClick={() => configureLaunch(m)}
        >
          <Play />
          {!m.supported ? '未配置引擎' : active ? '切换模型' : '启动模型'}
        </button>
      )
    if (activeDownload(m))
      return (
        <button
          disabled={m.status === 'pausing' || pending}
          className="fh-btn"
          onClick={() => control('model.pause', m)}
        >
          <Pause />
          {m.status === 'pausing' ? '暂停中' : '暂停下载'}
        </button>
      )
    if (m.status === 'invalid') return <span className="fh-error">模型分片不完整</span>
    return (
      <button
        className="fh-btn primary"
        disabled={
          !!download || pending || !online || (info?.free_bytes != null && m.size - m.bytes > info.free_bytes)
        }
        onClick={() => checkDownload({ model: m })}
      >
        <Download />
        {info?.free_bytes != null && m.size - m.bytes > info.free_bytes
          ? '磁盘空间不足'
          : m.status === 'paused'
            ? '继续下载'
            : '下载模型'}
      </button>
    )
  }
  function progress(m: LocalModel) {
    return (
      <div className="fh-progress">
        <div>
          <i style={{ width: Math.min(100, (m.bytes / m.size) * 100) + '%' }} />
        </div>
        <small>
          {m.status === 'verifying'
            ? '正在校验 SHA-256'
            : m.status === 'paused'
              ? '已暂停'
              : m.speed
                ? format(m.speed) + '/s'
                : '正在连接'}{' '}
          · {format(m.bytes)} / {format(m.size)} · {((m.bytes * 100) / m.size).toFixed(1)}%
        </small>
      </div>
    )
  }
  async function send(retry = false) {
    if (!canChat || !model || busy) return
    const text = retry ? turns.at(-2)?.content : draft.trim()
    if (!text) return
    const base = retry ? turns.slice(0, -2) : turns
    const row: Turn = { role: 'user', content: text }
    const previous = base.filter((m) => m.content.trim()).map(({ role, content }) => ({ role, content }))
    const messages: ChatMessage[] = [...previous.slice(-40), row]
    if (settings.system.trim()) messages.unshift({ role: 'system', content: settings.system.trim() })
    const id = chat?.id ?? crypto.randomUUID()
    const title = chat?.title ?? text.slice(0, 36)
    const update = (answer?: Answer) =>
      store((old) => [
        {
          id,
          title,
          updated: Date.now(),
          turns: [
            ...base,
            row,
            { role: 'assistant' as const, content: answer?.text ?? '', model: model.name, output: answer },
          ],
        },
        ...old.filter((c) => c.id !== id),
      ])
    generate(true)
    pin.current = true
    alert('')
    let accepted = false
    try {
      const result = await call('chat.send', {
        id: model.id,
        messages,
        temperature: settings.temperature,
        max_tokens: Math.min(settings.max_tokens, engine?.context ?? 4096),
      })
      accepted = true
      setKey(result.id)
      select(id)
      update()
      if (!retry) write('')
      for (;;) {
        const answer = await call('chat.read', { id: result.id })
        update(answer)
        if (answer.done) break
        await delay(65)
      }
    } catch (e) {
      alert(String(e).replace(/^Error: /, ''))
      if (accepted)
        store((cs) =>
          cs.map((c) =>
            c.id !== id
              ? c
              : {
                  ...c,
                  turns: c.turns.slice(0, -1).concat({
                    role: 'assistant',
                    content: c.turns.at(-1)?.content ?? '',
                    model: model.name,
                    output: {
                      text: '',
                      reasoning: '',
                      done: true,
                      tokens: 0,
                      elapsed: 0,
                      first_ms: 0,
                      finish: '',
                      error: '连接中断，请重新生成。',
                    },
                  }),
                },
          ),
        )
    } finally {
      generate(false)
      setKey('')
      setTimeout(() => input.current?.focus(), 30)
    }
  }
  const label = ready ? '运行中' : loading ? '正在启动' : '未启动'
  const status = (
    <span className={'fh-badge ' + (ready ? 'on' : loading ? 'wait' : '')}>
      <i />
      {label}
    </span>
  )
  const modelMenu = (
    <button disabled={busy} className="fh-select" onClick={() => setPanel('models')}>
      <ModelMark />
      {model?.name ?? '选择模型'}
      <ChevronDown />
    </button>
  )
  const composer = (
    <div className="fh-compose-wrap">
      <div className="fh-compose">
        <textarea
          ref={input}
          rows={1}
          aria-label="输入消息"
          maxLength={12000}
          placeholder={canChat ? '输入消息，按 Enter 发送…' : '写下你的问题，启动模型后即可发送…'}
          value={draft}
          onChange={(e) => write(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault()
              void send()
            }
          }}
        />
        <div className="fh-row">
          <button className="fh-adjust" onClick={() => setPanel('options')}>
            <Settings2 /> 对话设置
          </button>
          <div className="fh-controls">
            <span className="fh-hint">{draft.length ? draft.length + ' 字' : 'Shift + Enter 换行'}</span>
            {busy ? (
              <button
                className="fh-send"
                aria-label="停止生成"
                disabled={!key}
                onClick={() => call('chat.cancel', { id: key }).catch((e) => alert(String(e)))}
              >
                <Square fill="currentColor" />
              </button>
            ) : (
              <button
                className="fh-send"
                aria-label="发送"
                disabled={!draft.trim() || !canChat}
                onClick={() => send()}
              >
                <ArrowUp />
              </button>
            )}
          </div>
        </div>
      </div>
      <div className="fh-note">
        {canChat
          ? model.engine + ' 推理 · 对话保存在此客户端'
          : model?.status === 'installed'
            ? '选择上方的启动模型，即可开始对话'
            : '从模型库下载一个模型，或继续未完成的下载'}
      </div>
    </div>
  )
  const errorMsg =
    error ||
    (!online ? '与 FastLLM Hub 后台连接中断，正在重连…' : info?.error || (page === 'chat' && model?.error))
  if (page === 'agents' && route && info) {
    return (
      <Suspense fallback={<p>正在加载 Agent 工作区…</p>}>
        <Agents key={route.id} id={route.id} threadId={route.thread} go={go} info={info} chatBusy={busy} />
      </Suspense>
    )
  }
  return (
    <div className={'fh ' + (drawer ? 'drawer ' : '') + (collapse ? 'collapsed' : '')}>
      {drawer && <button aria-label="关闭侧栏" className="fh-scrim" onClick={() => showDrawer(false)} />}
      <div className="fh-side">
        <div className="fh-side-top">
          <Logo />
          FastLLM Hub
          <button
            aria-label="收起菜单"
            className="fh-icon"
            onClick={() => {
              setCollapse(true)
              showDrawer(false)
            }}
          >
            <PanelLeft />
          </button>
        </div>
        <button className="fh-new" disabled={busy} onClick={newChat}>
          <MessageSquarePlus />
          新建对话
        </button>
        <div className="fh-nav">
          {(
            [
              ['chat', '对话', MessageSquare],
              ['agents', 'Agent', Blocks],
              ['dashboard', '仪表盘', ChartNoAxesCombined],
              ['api', 'API 服务', Server],
              ['library', '模型库', Box],
            ] as const
          ).map(([k, title, Icon]) => (
            <button key={k} className={page === k ? 'selected' : ''} onClick={() => go(k)}>
              <Icon />
              {title}
              {k === 'library' && (
                <span>{download ? <LoaderCircle className="fh-spin" /> : installed.length}</span>
              )}
            </button>
          ))}
        </div>
        <div className="fh-history">
          <div className="fh-section-name">最近对话</div>
          {conversations.length ? (
            conversations.map((c) => (
              <div
                className={'fh-thread ' + (current === c.id && page === 'chat' ? 'selected' : '')}
                key={c.id}
              >
                <button
                  title={c.title}
                  disabled={busy && current !== c.id}
                  onClick={() => {
                    select(c.id)
                    pin.current = true
                    write('')
                    go('chat')
                  }}
                >
                  {c.title}
                </button>
                <button
                  className="fh-icon"
                  aria-label={'删除 ' + c.title}
                  disabled={busy}
                  onClick={() => {
                    setDeleteId(c.id)
                    setPanel('delete')
                  }}
                >
                  <Trash2 />
                </button>
              </div>
            ))
          ) : (
            <div className="fh-empty-history">新对话将显示在这里</div>
          )}
        </div>
        <div className="fh-bottom">
          <button className="fh-host" aria-label="运行管理" title="运行管理" onClick={() => go('runtime')}>
            <span>
              <Monitor />
            </span>
            <div>
              <strong>
                {info?.os === 'windows'
                  ? 'Windows'
                  : info?.os === 'linux'
                    ? 'Linux'
                    : (info?.os ?? 'FastLLM Hub')}{' '}
                · {active?.engine ?? 'FastLLM Hub'}
              </strong>
              <small>
                {online && info ? '已连接' : online ? '连接中' : '连接中断'} · v{info?.version ?? '—'}
              </small>
            </div>
            <i className={online ? '' : 'off'} />
          </button>
        </div>
      </div>
      <div className="fh-work">
        <div className="fh-top">
          <div className="fh-controls">
            <button
              className="fh-icon fh-open"
              aria-label="打开菜单"
              onClick={() => {
                setCollapse(false)
                showDrawer(true)
              }}
            >
              <PanelLeft />
            </button>
            {page === 'chat' ? (
              modelMenu
            ) : (
              <strong>
                {page === 'agents'
                  ? 'Agent'
                  : page === 'api'
                    ? 'API 服务'
                    : page === 'dashboard'
                      ? '仪表盘'
                      : page === 'library'
                        ? '模型库'
                        : '运行管理'}
              </strong>
            )}
            {page === 'chat' && model?.id === active?.id && status}
          </div>
          <div className="fh-controls">
            {page === 'chat' && !canChat && !turns.length ? null : page === 'chat' &&
              model &&
              (!active || model.id === active.id) ? (
              modelAction(model)
            ) : page === 'chat' && active ? (
              <button className="fh-btn" onClick={() => openModel(active)}>
                切回 {active.name}
              </button>
            ) : null}
            {page === 'agents' ? (
              <button className="fh-btn" onClick={() => go('runtime')}>
                <Cpu />
                {modelLabel(active) ?? '运行管理'}
                {ready ? ' · 运行中' : ''}
              </button>
            ) : (
              <button className="fh-icon" aria-label="参数设置" onClick={() => setPanel('options')}>
                <Settings2 />
              </button>
            )}
          </div>
        </div>
        {loading && engine && <StartupProgress engine={engine} name={active?.name ?? engine.id ?? ''} />}
        {!blocked && errorMsg && (
          <div className="fh-alert">
            <CircleAlert />
            {errorMsg}
            {error && (
              <button aria-label="关闭提示" onClick={() => alert('')}>
                <X />
              </button>
            )}
          </div>
        )}
        {!info ? (
          <div className="fh-center">
            {blocked ? (
              '连接已暂停'
            ) : (
              <>
                <LoaderCircle className="fh-spin" /> 正在连接推理服务
              </>
            )}
          </div>
        ) : page === 'chat' ? (
          <>
            {turns.length ? (
              <div
                ref={feed}
                className="fh-feed"
                onScroll={(e) => {
                  const b = e.currentTarget
                  pin.current = b.scrollHeight - b.scrollTop - b.clientHeight < 90
                }}
              >
                <div className="fh-turns">
                  {turns.map((t, i) => (
                    <ChatTurn
                      key={i}
                      turn={t}
                      inflight={busy && i === turns.length - 1}
                      retry={!busy && canChat && i === turns.length - 1 ? () => send(true) : undefined}
                    />
                  ))}
                </div>
              </div>
            ) : (
              <div className="fh-center">
                <div className="fh-hero">
                  <Wave />
                  <h1>{canChat ? '今天想聊些什么？' : loading ? '正在启动本地模型' : '从本地模型开始'}</h1>
                  <div className="fh-sub">
                    {canChat
                      ? model.name + ' 已就绪，消息由当前推理服务处理。'
                      : loading
                        ? (active?.name ?? '模型') + ' 就绪后即可对话。'
                        : !model?.supported
                          ? '需要配置 ' + (model?.engine ?? '推理引擎') + '，请查看运行管理。'
                          : model?.status === 'installed'
                            ? model.name + ' 已安装，启动后即可对话。'
                            : '选择并下载模型，即可开始对话。'}
                  </div>
                  {model && (activeDownload(model) || model.status === 'paused') && progress(model)}
                  {!canChat && (
                    <div className="fh-controls fh-center-actions">
                      {model && model.supported && (!active || active.id === model.id) ? (
                        modelAction(model)
                      ) : active ? (
                        <button className="fh-btn primary" onClick={() => openModel(active)}>
                          切回 {active.name}
                        </button>
                      ) : (
                        <button className="fh-btn" onClick={() => go('runtime')}>
                          查看运行管理
                        </button>
                      )}
                      <button className="fh-btn" onClick={() => go('library')}>
                        浏览模型库
                        <ArrowRight />
                      </button>
                    </div>
                  )}
                  {canChat && (
                    <div className="fh-prompts">
                      {promptIdeas.map(({ icon: Icon, title, text }) => (
                        <button
                          key={title}
                          onClick={() => {
                            write(text)
                            input.current?.focus()
                          }}
                        >
                          <Icon />
                          {title}
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              </div>
            )}
            {composer}
          </>
        ) : (
          <div className="fh-scroll" key={page}>
            <div className="fh-container">
              {page === 'agents' ? (
                <Suspense fallback={<p>正在加载 Agent 列表…</p>}>
                  <AgentHome />
                </Suspense>
              ) : page === 'api' ? (
                <Suspense fallback={<p>正在加载 API 服务…</p>}>
                  <ApiService info={info} go={go} />
                </Suspense>
              ) : page === 'dashboard' ? (
                <Suspense fallback={<p>正在加载仪表盘…</p>}>
                  <Dashboard info={info} go={go} />
                </Suspense>
              ) : page === 'library' ? (
                <>
                  <div className="fh-heading">
                    <div>
                      <h1>模型库</h1>
                      <p>
                        从 ModelScope 下载到推理节点
                        {info?.free_bytes != null && ' · 磁盘可用 ' + format(info.free_bytes)}
                      </p>
                    </div>
                    <button className="fh-btn" disabled={!online || !info} onClick={() => setPanel('import')}>
                      <FileDown />
                      导入配置
                    </button>
                    <label className="fh-search">
                      <Search />
                      <input
                        type="search"
                        value={query}
                        onChange={(e) => search(e.target.value)}
                        placeholder="搜索模型或量化格式"
                      />
                    </label>
                  </div>
                  <Suspense fallback={null}>
                    <ModelFit
                      info={info}
                      select={(q) => {
                        restrict('all')
                        search(q)
                      }}
                    />
                  </Suspense>
                  <div className="fh-tabs">
                    {(
                      [
                        ['all', '全部模型', list.length],
                        ['local', '已安装', installed.length],
                        [
                          'download',
                          '下载任务',
                          list.filter((m) => activeDownload(m) || m.status === 'paused').length,
                        ],
                      ] as const
                    ).map(([k, t, n]) => (
                      <button className={filter === k ? 'selected' : ''} key={k} onClick={() => restrict(k)}>
                        {t}
                        <small>{n}</small>
                      </button>
                    ))}
                  </div>
                  <div className="fh-models">
                    {filtered.map((m) => (
                      <section key={m.id} className="fh-card">
                        <div className="fh-row">
                          <div className="fh-controls">
                            <ModelMark />
                            <div>
                              <h2>{m.name}</h2>
                              <small>
                                {m.engine} · {m.quant}
                                {m.size ? ' · ' + format(m.size) : ''}
                              </small>
                            </div>
                          </div>
                          {m.id === engine?.id ? (
                            status
                          ) : m.local ? (
                            <small title={m.file}>本地权重</small>
                          ) : m.status === 'installed' ? (
                            <span className="fh-local">
                              <CheckCheck />
                              已安装
                            </span>
                          ) : null}
                        </div>
                        <p>{m.intro}</p>
                        {!m.local && m.revision && (
                          <div className="fh-weight-meta">
                            <a
                              href={'https://www.modelscope.cn/models/' + m.repo}
                              target="_blank"
                              rel="noreferrer"
                              title={m.repo + '@' + m.revision}
                            >
                              ModelScope · {m.revision.slice(0, 8)} <ExternalLink />
                            </a>
                            {m.verified && <span>SHA-256 通过</span>}
                            {(m.status === 'installed' || (m.status === 'invalid' && m.managed)) &&
                              !download &&
                              m.id !== engine?.id && (
                                <button onClick={() => control('model.verify', m)} disabled={pending}>
                                  校验文件
                                </button>
                              )}
                            {m.id !== engine?.id &&
                              !activeDownload(m) &&
                              (m.managed || m.status === 'paused') && (
                                <button disabled={pending} onClick={() => askRemove(m)}>
                                  {m.status === 'paused' ? '清除缓存' : '移除'}
                                </button>
                              )}
                          </div>
                        )}
                        {(activeDownload(m) || m.status === 'paused') && progress(m)}
                        {m.error && <div className="fh-error">{m.error}</div>}
                        <div className="fh-row fh-card-foot">
                          {m.id === engine?.id && ready ? (
                            <button className="fh-text" onClick={() => openModel(m)}>
                              <MessageSquare />
                              开始对话
                            </button>
                          ) : m.status === 'installed' ? (
                            <small title={m.file}>{m.supported ? '权重已就绪' : '待配置引擎'}</small>
                          ) : m.local ? (
                            <small title={m.file}>请检查节点目录</small>
                          ) : (
                            <small>{m.bytes ? '剩余 ' + format(m.size - m.bytes) : '支持断点续传'}</small>
                          )}
                          {modelAction(m)}
                        </div>
                      </section>
                    ))}
                  </div>
                  {!filtered.length && (
                    <div className="fh-blank">
                      <ListFilter />
                      <h2>
                        {query
                          ? '没有符合条件的模型'
                          : filter === 'download'
                            ? '暂无下载任务'
                            : '尚未下载模型'}
                      </h2>
                      <button
                        className="fh-text"
                        onClick={() => {
                          restrict('all')
                          search('')
                        }}
                      >
                        查看全部模型
                      </button>
                    </div>
                  )}
                  <div className="fh-storage">
                    <FolderOpen />
                    <div>
                      下载目录<small>{info.directory}</small>
                    </div>
                    <CopyText text={info.directory} />
                  </div>
                </>
              ) : (
                <>
                  <div className="fh-heading">
                    <div>
                      <h1>运行管理</h1>
                      <p>管理推理节点、模型进程与资源</p>
                    </div>
                    <button className="fh-btn" onClick={() => setPanel('options')}>
                      <Settings2 />
                      运行参数
                    </button>
                  </div>
                  <div className="fh-card fh-run">
                    <div className="fh-row">
                      <h2>
                        <Gauge />
                        推理服务
                      </h2>
                      {status}
                    </div>
                    {active ? (
                      <>
                        <div className="fh-running">
                          <ModelMark />
                          <div>
                            <h2>{active.name}</h2>
                            <small>
                              {active.engine} · {active.quant}
                            </small>
                          </div>
                          {modelAction(active)}
                        </div>
                        <div className="fh-metrics">
                          {[
                            ['进程 ID', engine?.pid],
                            ['计算设备', ready ? engine?.device || '自动选择' : '—'],
                            ['上下文', engine?.context],
                            ['加载耗时', duration(engine?.loaded_ms ?? engine?.elapsed ?? 0)],
                          ].map(([t, v]) => (
                            <div key={t}>
                              <small>{t}</small>
                              <strong>{v ?? '—'}</strong>
                            </div>
                          ))}
                        </div>
                        {ready && (
                          <div className="fh-row">
                            <span>
                              {engine?.concurrency ?? 1} 并发 · 前缀缓存{engine?.prefix_cache ? '开' : '关'}{' '}
                              {engine?.plan &&
                                ' · ' +
                                  (engine.plan.mode === 'gpu' ? 'GPU 计算' : '混合推理') +
                                  ' · ' +
                                  (engine.plan.speculative === 'off'
                                    ? '无推测'
                                    : engine.plan.speculative.toUpperCase() +
                                      ' × ' +
                                      engine.plan.draft_tokens)}
                            </span>
                            {!engine?.attached && (
                              <button
                                className="fh-text"
                                disabled={pending || busy}
                                onClick={() => configureLaunch(active)}
                              >
                                调整配置
                              </button>
                            )}
                            <button className="fh-text" onClick={() => openModel(active)}>
                              进入对话
                              <ArrowRight />
                            </button>
                          </div>
                        )}
                      </>
                    ) : (
                      <div className="fh-blank">
                        <Cpu />
                        <h2>没有运行中的模型</h2>
                        <button className="fh-btn" onClick={() => go('library')}>
                          前往模型库
                        </button>
                      </div>
                    )}
                  </div>
                  <Suspense fallback={<p>正在加载更新中心…</p>}>
                    <UpdateCenter info={info} />
                  </Suspense>
                  <div className="fh-card fh-run">
                    <h2>
                      <HardDrive />
                      运行环境
                    </h2>
                    {[...new Set(info.models.map((m) => m.engine))].map((name) => (
                      <div key={name} className="fh-detail">
                        <b>{name}</b>
                        <span>
                          {info.runtimes?.[name] ??
                            (name === 'fastq4' ? info.runtime : null) ??
                            '请在 Linux 节点设置 FASTLLM_HUB_' + name.toUpperCase()}
                        </span>
                      </div>
                    ))}
                    {installed.map((m) => (
                      <div key={m.id} className="fh-detail">
                        <b>{modelLabel(m)}</b>
                        <span>{m.file}</span>
                      </div>
                    ))}
                    <div className="fh-detail">
                      <b>下载目录</b>
                      <span>{info.directory}</span>
                    </div>
                    <button
                      className="fh-text"
                      disabled={busy}
                      onClick={() => {
                        location.hash = 'lab'
                        location.reload()
                      }}
                    >
                      开发者演练 <ExternalLink />
                    </button>
                  </div>
                </>
              )}
            </div>
          </div>
        )}
      </div>
      {downloadCheck && (
        <Modal title={downloadCheck.warning ? '当前节点可能无法运行此模型' : '正在检查引擎与显卡'} close={() => checkDownload(undefined)}>
          <p>{downloadCheck.model.name} · {format(downloadCheck.model.size)}</p>
          <p>下载目标为 {info?.os} 节点的 {info?.directory}</p>
          {downloadCheck.warning && <>
            <p>{downloadCheck.warning}</p>
            {info?.os === 'windows' && <p>如需在 Linux 节点推理，请先通过 SSH 转发节点端口，再用浏览器打开转发地址，或用桌面端 --connect 连接。权重将保存在对应节点。</p>}
          </>}
          <div className="fh-controls">
            <button className="fh-btn" onClick={() => checkDownload(undefined)}>取消</button>
            {downloadCheck.warning && <>
              <button className="fh-btn" disabled={pending || !online || !!download} onClick={() => {
                checkDownload(undefined)
                void control('model.download', downloadCheck.model)
              }}>仅下载权重</button>
              <button className="fh-btn primary" onClick={() => { checkDownload(undefined); go('runtime') }}>前往运行管理</button>
            </>}
          </div>
        </Modal>
      )}
      {removeModel && (
        <Modal
          title={removeModel.status === 'paused' ? '清除未完成的下载' : '移除模型权重'}
          close={() => askRemove(undefined)}
        >
          <p>
            {removeModel.name} · {format(removeModel.bytes)}
          </p>
          <p>将删除推理节点上的这些文件。会话、启动预设与外部目录均保留。</p>
          <div className="fh-controls">
            <button className="fh-btn" onClick={() => askRemove(undefined)}>
              取消
            </button>
            <button className="fh-btn primary" disabled={pending} onClick={() => removeWeight(removeModel)}>
              确认删除
            </button>
          </div>
        </Modal>
      )}
      {panel === 'models' && (
        <Modal title="选择模型" close={() => setPanel(null)}>
          {installed.map((m) => (
            <button
              disabled={!!active && active.id !== m.id && (loading || !m.supported)}
              className="fh-choice"
              key={m.id}
              onClick={() => openModel(m)}
            >
              <ModelMark />
              {m.name}
              {m.id === engine?.id && status}
              {m.id === model?.id && <Check />}
            </button>
          ))}
          <button className="fh-choice" onClick={() => go('library')}>
            <FileDown />
            浏览和下载模型
            <ArrowRight />
          </button>
        </Modal>
      )}
      {panel === 'import' && info && (
        <Modal title="导入配置" close={() => setPanel(null)}>
          <Suspense fallback={<p>正在读取模型库…</p>}>
            <ShareImport
              text={shareText}
              change={setShareText}
              info={info}
              busy={pending || busy || loading || !online}
              downloading={!!download}
              preview={configureLaunch}
              runtime={() => go('runtime')}
              download={(model) => {
                setPanel(null)
                checkDownload({ model })
              }}
            />
          </Suspense>
        </Modal>
      )}
      {panel === 'switch' && target && (
        <Modal title="启动配置" close={() => setPanel(null)}>
          <Suspense fallback={<p>正在加载启动配置…</p>}>
            <LaunchPanel
              key={target.id + ':' + (engine?.pid ?? 'idle')}
              shared={shared}
              initial={
                shared?.options ??
                (active?.id === target.id ? (engine?.options ?? { context: engine?.context }) : undefined)
              }
              model={target}
              active={active}
              disabled={busy || pending || loading || !online}
              onStart={(choice) => control(choice || !active ? 'engine.start' : 'switch', target, choice)}
            />
          </Suspense>
        </Modal>
      )}
      {panel === 'delete' && (
        <Modal title="删除这条对话？" close={() => setPanel(null)}>
          <p>将从此客户端移除对话记录，此操作无法撤销。</p>
          <div className="fh-row">
            <button className="fh-btn" onClick={() => setPanel(null)}>
              取消
            </button>
            <button
              className="fh-btn danger"
              onClick={() => {
                store((cs) => cs.filter((c) => c.id !== deleteId))
                if (current === deleteId) select('')
                setPanel(null)
              }}
            >
              确认删除
            </button>
          </div>
        </Modal>
      )}
      {panel === 'options' && (
        <Modal title="对话与运行参数" close={() => setPanel(null)}>
          <label>
            系统提示词
            <textarea
              value={settings.system}
              rows={3}
              maxLength={3000}
              onChange={(e) => configure({ ...settings, system: e.target.value })}
              placeholder="可选，例如：请用简洁的中文回答。"
            />
          </label>
          <label>
            温度 <b>{settings.temperature.toFixed(2)}</b>
            <input
              type="range"
              min="0"
              max="1.5"
              step=".05"
              value={settings.temperature}
              onChange={(e) => configure({ ...settings, temperature: Number(e.target.value) })}
            />
          </label>
          <label>
            最大输出
            <select
              value={settings.max_tokens}
              onChange={(e) => configure({ ...settings, max_tokens: +e.target.value })}
            >
              {[128, 256, 512, 768, 1024, 2048, 4096].map((t) => (
                <option key={t} value={t}>
                  {t} tokens
                </option>
              ))}
            </select>
          </label>
          {model?.status === 'installed' &&
            model.supported &&
            !(engine?.attached && engine.id === model.id) && (
              <button
                className="fh-btn"
                disabled={pending || busy || loading}
                onClick={() => configureLaunch(model)}
              >
                配置模型启动参数
              </button>
            )}

          <div className="fh-row">
            <button
              className="fh-text"
              onClick={() => configure({ temperature: 0.65, max_tokens: 768, system: '' })}
            >
              <RotateCw />
              恢复默认
            </button>
            <button className="fh-btn primary" onClick={() => setPanel(null)}>
              完成
            </button>
          </div>
        </Modal>
      )}
    </div>
  )
}
