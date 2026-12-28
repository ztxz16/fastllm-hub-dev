import { lazy, Suspense, useEffect, useState, useRef, type ReactNode } from 'react'
import Markdown from 'react-markdown'
import gfm from 'remark-gfm'
import {
  ArrowUp,
  ArrowLeft,
  Server,
  Check,
  ChevronDown,
  CircleAlert,
  Copy,
  Cpu,
  ExternalLink,
  Gauge,
  ChartNoAxesCombined,
  HardDrive,
  LoaderCircle,
  MessageSquare,
  MessageSquarePlus,
  PanelLeft,
  PanelsTopLeft,
  Maximize2,
  Minimize2,
  RefreshCcw,
  Settings2,
  Stethoscope,
  Square,
  Trash2,
  X,
  Languages,
  CodeXml,
  PenLine,
  Monitor,
  Box,
  Blocks,
  ArrowRight,
  RotateCw,
} from 'lucide-react'
import {
  call,
  pollVisible,
  type StudioState,
  type LocalModel,
  type Answer,
  type ChatMessage,
  type InstallOptions,
  type SetupOptions,
  type PlanChoice,
  type LaunchPreset,
  type MediaEdit,
  type MediaModel,
} from './api'
import { agentRoute } from './agentThreads'
import { modelLabel } from './metrics'
import { useAdvice } from './ModelFit'
import { LibraryHome, RunningModels, useLaunchPresets, type LaunchEntry } from './Library'
import { activeDownload, InstallPlan, type FileCommand } from './Downloads'
import type { SharedLaunch } from './share'
import { isResourceError, nextTitle } from './launchResources'
import type { Entry } from '../vendor/fastllm-bench/core/catalog.js'
import { useReplay } from './useReplay'
import './studio.css'
import './guide.css'
import type { ModelPage } from './ModelManager'
const ModelManager = lazy(() => import('./ModelManager'))
const EntryPicker = lazy(() => import('./EntryPicker'))
const MediaEditor = lazy(async () => ({ default: (await import('./Media')).MediaEditor }))
const MediaLibrary = lazy(() => import('./Media'))
const Storage = lazy(() => import('./Storage'))
const Doctor = lazy(() => import('./Doctor'))

const LaunchPanel = lazy(async () => ({ default: (await import('./Launch')).LaunchPanel }))
const ShareImport = lazy(async () => ({ default: (await import('./ShareImport')).ShareImport }))
const Community = lazy(() => import('./Community'))
const Dashboard = lazy(async () => ({ default: (await import('./Dashboard')).Dashboard }))
const Agents = lazy(async () => ({ default: (await import('./Agents')).Agents }))
const AgentHome = lazy(async () => ({ default: (await import('./Agents')).AgentHome }))
const UpdateCenter = lazy(async () => ({ default: (await import('./Agents')).UpdateCenter }))
const ApiService = lazy(async () => ({ default: (await import('./ApiService')).ApiService }))
type Page = 'chat' | 'library' | 'manage' | 'runtime' | 'dashboard' | 'agents' | 'api'
function currentPage(): Page {
  if (agentRoute()) return 'agents'
  switch (location.hash) {
    case '#chat':
      return 'chat'
    case '#agents':
      return 'agents'
    case '#api':
      return 'api'
    case '#dashboard':
      return 'dashboard'
    case '#manage':
      return 'manage'
    case '#runtime':
      return 'runtime'
    default:
      return 'library'
  }
}
type Turn = ChatMessage & { model?: string; output?: Answer }
type Conversation = { id: string; title: string; turns: Turn[]; updated: number }
const format = (n: number) =>
  n > 1073741824 ? (n / 1073741824).toFixed(2) + ' GiB' : (n / 1048576).toFixed(n > 10485760 ? 0 : 1) + ' MiB'
const duration = (ms: number) => (ms < 1000 ? Math.round(ms) + ' ms' : (ms / 1000).toFixed(1) + ' 秒')
function StartupProgress({ engine, name }: { engine: StudioState['engine']; name: string }) {
  const stopping = engine.status === 'stopping'
  const stage = engine.stage ?? 'preparing'
  const phase = stopping
    ? '正在取消启动'
    : {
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
        {percent != null && (
          <b>
            {estimated ? '读取参考 ' : '本阶段 '}
            {percent}%
          </b>
        )}
        <span>{duration(engine.elapsed ?? 0)}</span>
      </div>
      <progress aria-label={estimated ? '进程读取量相对预计读取量' : phase} value={percent} max={100} />
      <small>
        {engine.read_bytes ? '进程已读取 ' + format(engine.read_bytes) : '等待引擎响应'}
        {estimated && engine.expected_read_bytes ? ' · 预计读取 ' + format(engine.expected_read_bytes) : ''}
        {idle >= 60 && !stopping
          ? ' · ' + idle + ' 秒未检测到新进展'
          : estimated
            ? ' · 读取比例仅供参考'
            : ''}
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
function Modal({
  title,
  close,
  children,
  hidden,
}: {
  title: string
  close: () => void
  children: ReactNode
  hidden?: boolean
}) {
  useEffect(() => {
    if (hidden) return
    function escape(e: KeyboardEvent) {
      if (e.key === 'Escape') close()
    }
    document.addEventListener('keydown', escape)
    return () => document.removeEventListener('keydown', escape)
  }, [close, hidden])
  return (
    <div
      className="fh-backdrop"
      hidden={hidden}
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
  const [page, setPage] = useState<Page>(currentPage)
  const [info, setInfo] = useState<StudioState>()
  const [connected, setOnline] = useState(true)
  const online = connected && !blocked
  const [drawer, showDrawer] = useState(false)
  const [collapse, setCollapse] = useState(false)
  const [racing, setRacing] = useState(() => read<string>('dashboard.skin', 'race') === 'race')
  const [focus, setFocus] = useState(false)
  useEffect(() => {
    if (!focus) return
    if (page !== 'dashboard' || !racing) {
      setFocus(false)
      return
    }
    const exit = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setFocus(false)
    }
    window.addEventListener('keydown', exit)
    return () => window.removeEventListener('keydown', exit)
  }, [focus, page, racing])
  const [panel, setPanel] = useState<
    | 'models'
    | 'external'
    | 'confirmLaunch'
    | 'deletePreset'
    | 'addEntry'
    | 'textEdit'
    | 'mediaEdit'
    | 'options'
    | 'delete'
    | 'switch'
    | 'import'
    | 'community'
    | 'reproduce'
    | 'storage'
    | 'doctor'
    | null
  >(null)
  const [shareText, setShareText] = useState('')
  const [reference, setReference] = useState<Entry>()
  const [autoMeasure, setAutoMeasure] = useState(true)
  const replay = useReplay(info, online)
  const reproducing = panel === 'reproduce'
  const [shared, setShared] = useState<SharedLaunch>()
  const [target, setTarget] = useState<LocalModel>()
  const [editing, setEditing] = useState<LaunchPreset>()
  const [openResources, setOpenResources] = useState(false)
  const [suggestedTitle, setSuggestedTitle] = useState<string>()
  const [mediaEdit, setMediaEdit] = useState<MediaEdit>()
  const [toRemove, setToRemove] = useState<LaunchPreset | MediaModel>()
  const [replacement, setReplacement] = useState<LaunchEntry>()
  const [planning, setPlanning] = useState<LaunchEntry>()
  const saved = useLaunchPresets(page === 'library' || page === 'manage', online && !!info)
  const [deleteId, setDeleteId] = useState('')
  const [filter, restrict] = useState<ModelPage>('managed')
  const [pending, lock] = useState(false)
  const [error, alert] = useState('')
  const [draft, write] = useState('')
  const [route, routeTo] = useState(agentRoute)
  useEffect(() => {
    const sync = () => {
      const agent = agentRoute()
      routeTo(agent)
      setPage(currentPage())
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
  const model = active
  const installed = list.filter((m) => m.status === 'installed')
  const unavailable = saved.presets.filter((p) => !installed.some((m) => m.id === p.id))
  const inventory = [...list, ...(info?.assets ?? []), ...(info?.drafts ?? [])]
  const download = inventory.find(activeDownload)
  const setup = info?.setup
  const preparing = !!setup && setup.stage !== 'failed'
  const [downloadCheck, checkDownload] = useState<{
    model: LocalModel
    repair?: boolean
    includeDraft?: boolean
  }>()
  const { advice, refreshAdvice } = useAdvice(
    info,
    online &&
      ((page === 'manage' && filter === 'all') ||
        !!downloadCheck ||
        panel === 'import' ||
        panel === 'community' ||
        reproducing),
  )
  const ready = engine?.status === 'ready',
    loading = engine?.status === 'loading' || engine?.status === 'stopping'
  const canChat =
    online && ready && !replay.pending && !!model && (engine?.protocols?.includes('chat/completions') ?? true)
  const chat = conversations.find((c) => c.id === current)
  const turns = chat?.turns ?? []
  function updateMedia(next: StudioState) {
    ++seq.current
    setInfo(next)
    refreshAdvice()
  }
  function openMedia(item: MediaEdit) {
    setMediaEdit(item)
    setPanel('mediaEdit')
  }
  function pickModel() {
    if (!info) return null
    return (
      <Suspense fallback={<p>正在读取可用模型…</p>}>
        <EntryPicker
          info={info}
          text={(m) => newEntry(m)}
          media={(m) => openMedia({ model: m, create: true })}
          download={() => manage('all')}
          local={() => setPanel('external')}
          share={() => setPanel('import')}
          community={() => setPanel('community')}
        />
      </Suspense>
    )
  }
  function mediaLibrary() {
    if (!info?.media || (!info.media.models.length && !info.media.error)) return null
    return (
      <Suspense fallback={<p>正在读取媒体模型…</p>}>
        <MediaLibrary
          data={info.media}
          textReady={ready}
          disabled={!online || pending || loading || preparing}
          refresh={updateMedia}
          open={openMedia}
          remove={(m) => {
            setToRemove(m)
            setPanel('deletePreset')
          }}
        />
      </Suspense>
    )
  }
  function manage(tab: typeof filter) {
    restrict(tab)
    go('manage')
  }
  function go(p: Page) {
    setPage(p)
    const hash = p === 'library' ? '' : '#' + p
    if (location.hash !== hash) {
      const url = hash || location.pathname + location.search
      if (route || (page === 'library' && p === 'manage')) history.pushState(null, '', url)
      else history.replaceState(null, '', url)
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
  function configureLaunch(m: LocalModel, preset?: SharedLaunch, editing?: LaunchPreset, resources = false) {
    setOpenResources(resources)
    setShared(preset)
    setEditing(editing)
    setTarget(m)
    setPanel('switch')
  }
  function newEntry(model: LocalModel, copy?: LaunchPreset) {
    const name = nextTitle(
      copy ? copy.name + ' 副本' : '日常对话',
      saved.presets.filter((p) => p.id === model.id).map((p) => p.name),
    )
    showLaunch({ model, preset: { id: model.id, name: '', options: copy?.options ?? {} } }, false, name)
  }
  function showLaunch({ model, preset }: LaunchEntry, resources = false, title?: string) {
    setSuggestedTitle(title)
    setEditing(preset)
    setOpenResources(resources)
    setShared(undefined)
    setTarget(model)
    setPanel('textEdit')
  }
  function confirmDeleteConfig(p: LaunchPreset) {
    setToRemove(p)
    setPanel('deletePreset')
  }
  async function deleteConfig(p: LaunchPreset | MediaModel) {
    if (pending) return
    lock(true)
    setPanel(null)
    try {
      if ('group' in p) updateMedia(await call('media.remove', { id: p.id }))
      else {
        await call('preset.delete', { id: p.id, name: p.name })
        saved.reload()
      }
    } catch (e) {
      alert(String(e))
    } finally {
      lock(false)
    }
  }
  function startEntry(item: LaunchEntry) {
    if (active) {
      setReplacement(item)
      setPanel('confirmLaunch')
    } else void control('engine.start', item.model, { quick: item })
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
        return (s.setup && s.setup.stage !== 'failed') ||
          s.models.some(activeDownload) ||
          s.assets?.some(activeDownload) ||
          s.drafts?.some(activeDownload) ||
          s.media?.models.some((m) => m.status === 'loading' || m.status === 'stopping') ||
          s.media?.agent.status === 'checking' ||
          s.engine.status === 'loading'
          ? 450
          : 2000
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
    method: 'engine.start' | 'engine.stop' | FileCommand | 'switch',
    m: LocalModel,
    config: { selection?: PlanChoice; options?: InstallOptions; quick?: LaunchEntry } = {},
  ) {
    if (pending) return
    const { quick, options } = config
    let selection = config.selection
    lock(true)
    alert('')
    setPanel(null)
    ++seq.current
    try {
      if (quick) {
        setPlanning(quick)
        const { plan_id } = await call('engine.plan', { id: m.id, options: quick.preset?.options ?? {} })
        let preview = await call('engine.plan.read', { id: plan_id })
        const deadline = Date.now() + 120000
        while (preview.status === 'planning') {
          if (Date.now() > deadline) throw Error('检查启动配置超时，请稍后重试。')
          await delay(200)
          preview = await call('engine.plan.read', { id: plan_id })
        }
        if (!preview.plans.length) {
          showLaunch(quick)
          return
        }
        // Do not interrupt a model started by another client while we were planning.
        const latest = await call('studio.state', null)
        if (
          latest.engine.status !== (engine?.status ?? 'idle') ||
          latest.engine.instance !== engine?.instance ||
          latest.engine.id !== engine?.id
        ) {
          setInfo(latest)
          throw Error('运行中的模型已变化，请重新选择。')
        }
        selection = { plan_id, candidate: 0 }
      }
      if (method === 'switch') {
        if (!active || busy || !ready) return
        const stopped = await call('engine.stop', { id: active.id })
        setInfo(stopped)
        method = 'engine.start'
      }
      const s =
        method === 'engine.start'
          ? await call(
              method,
              selection
                ? { id: m.id, ...selection, preset: quick?.preset?.name || undefined }
                : { id: m.id, context: 16384 },
            )
          : method === 'model.install'
            ? await call(method, { id: m.id, revision: m.revision!, ...options })
            : method === 'model.repair'
              ? await call(method, { id: m.id, revision: m.revision! })
              : await call(method, { id: m.id })
      ++seq.current
      setInfo(s)
      setOnline(true)
      if (method === 'engine.start' && page === 'manage') go('library')
    } catch (e) {
      const message = String(e).replace(/^Error: /, '')
      if (quick && !selection && isResourceError(message)) showLaunch(quick, true)
      else if (quick && message.includes('兼容启动')) showLaunch(quick)
      else alert(message)
    } finally {
      setPlanning(undefined)
      lock(false)
    }
  }
  const [removeModel, askRemove] = useState<LocalModel>()
  async function guidedStart(m?: LocalModel, ticket?: string, options?: SetupOptions) {
    if (pending) return
    lock(true)
    alert('')
    checkDownload(undefined)
    if (options?.shared) {
      if (reproducing && reference) setShareText(reference.s.code)
      setPanel(null)
    }
    ++seq.current
    try {
      const state =
        m && ticket
          ? await call('setup.begin', { id: m.id, ticket, ...options })
          : await call('setup.cancel', { id: setup!.token })
      ++seq.current
      setInfo(state)
      if (m) {
        if (reproducing && options?.shared && reference && autoMeasure && state.setup?.token) {
          replay.schedule(reference, state.setup.token)
          go('dashboard')
        } else {
          replay.cancel()
          go('chat')
        }
      } else replay.cancel()
    } catch (e) {
      alert(String(e).replace(/^Error: /, ''))
      refreshAdvice()
    } finally {
      lock(false)
    }
  }
  function clearPartial(m: LocalModel) {
    return m.status === 'paused' || m.status === 'failed' || (m.status === 'available' && m.bytes > 0)
  }
  function viewQueue() {
    manage('download')
  }
  async function removeWeight(m: LocalModel) {
    if (pending || (!m.imported && !m.revision)) return
    lock(true)
    try {
      const state = m.imported
        ? await call('storage.detach', { id: m.id })
        : await call('model.remove', { id: m.id, revision: m.revision!, partial: clearPartial(m) })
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
    <button disabled={busy} aria-label="选择模型" className="fh-select" onClick={() => setPanel('models')}>
      <ModelMark />
      {ready ? model?.name : '选择模型'}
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
          : preparing || loading
            ? '模型就绪后即可发送消息'
            : '请在模型库启动支持对话的模型'}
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
    <div
      className={
        'fh ' +
        (drawer ? 'drawer ' : '') +
        (collapse ? 'collapsed ' : '') +
        (page === 'dashboard' && racing ? 'fh-race' + (focus ? ' race-focus' : '') : '')
      }
    >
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
        <div className="fh-nav">
          {(
            [
              ['library', '模型库', Box],
              ['chat', '对话', MessageSquare],
              ['agents', 'Agent', Blocks],
              ['dashboard', '仪表盘', ChartNoAxesCombined],
              ['api', 'API 服务', Server],
            ] as const
          ).map(([k, title, Icon]) => (
            <button
              key={k}
              className={page === k || (k === 'library' && page === 'manage') ? 'selected' : ''}
              onClick={() => go(k)}
            >
              <Icon />
              {title}
            </button>
          ))}
        </div>
        <button className="fh-new" disabled={busy} onClick={newChat}>
          <MessageSquarePlus />
          新建对话
        </button>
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
                · {page === 'library' || page === 'manage' ? 'FastLLM Hub' : active?.engine ?? 'FastLLM Hub'}
              </strong>
              <small>
                {online && info ? (ready ? '模型就绪' : '服务就绪') : online ? '连接中' : '连接中断'} · v
                {info?.version ?? '—'}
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
            ) : page === 'manage' ? (
              <button className="lib-back" onClick={() => go('library')}>
                <ArrowLeft />
                返回启动项
              </button>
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
            {page === 'chat' && active && status}
          </div>
          <div className="fh-controls">
            {page === 'dashboard' && (
              <>
                <div className="db-skins" role="group" aria-label="仪表盘皮肤">
                  {(['classic', 'race'] as const).map((skin) => (
                    <button
                      key={skin}
                      aria-pressed={racing === (skin === 'race')}
                      onClick={() => {
                        setRacing(skin === 'race')
                        try {
                          localStorage.setItem('fastllm-hub.dashboard.skin', JSON.stringify(skin))
                        } catch {
                          /* Storage may be disabled in a private web view. */
                        }
                      }}
                    >
                      {skin === 'race' ? (
                        <>
                          <Gauge />
                          赛道
                        </>
                      ) : (
                        <>
                          <PanelsTopLeft />
                          经典
                        </>
                      )}
                    </button>
                  ))}
                </div>
                {racing && (
                  <button
                    className="fh-icon race-zoom"
                    aria-label={focus ? '退出专注模式' : '专注模式'}
                    title={focus ? '退出专注模式 (Esc)' : '专注模式'}
                    aria-pressed={focus}
                    onClick={() => setFocus(!focus)}
                  >
                    {focus ? <Minimize2 /> : <Maximize2 />}
                  </button>
                )}
              </>
            )}
            {page === 'agents' && (
              <button
                className="fh-btn lib-top-model"
                aria-label="选择模型"
                onClick={() => setPanel('models')}
              >
                <Cpu />
                <span>{ready ? active?.name : '选择模型'}</span>
                <ChevronDown />
              </button>
            )}
            {page === 'chat' && (
              <button className="fh-icon" aria-label="参数设置" onClick={() => setPanel('options')}>
                <Settings2 />
              </button>
            )}
          </div>
        </div>
        {loading && engine && <StartupProgress engine={engine} name={active?.name ?? engine.id ?? ''} />}
        {replay.task && (replay.task.phase !== 'done' || page !== 'dashboard') && (
          <div className={'guide-stage ' + replay.task.phase} role="status">
            <span>
              {replay.task.error ||
                (replay.task.phase === 'waiting'
                  ? '模型就绪后自动测速 · 4 轮'
                  : replay.running
                    ? '复现测速 · 第 ' + replay.task.round + ' / 4 轮'
                    : '复现测速完成')}
            </span>
            {page !== 'dashboard' && (
              <button className="fh-text" onClick={() => go('dashboard')}>
                查看仪表盘
              </button>
            )}
            <button className="fh-text" onClick={replay.cancel}>
              {replay.pending ? '取消测速' : '关闭'}
            </button>
          </div>
        )}
        {setup && (
          <div className={'guide-stage ' + setup.stage} role="status">
            {preparing ? <LoaderCircle size={16} className="fh-spin" /> : <CircleAlert size={16} />}
            <span>
              <b>{list.find((m) => m.id === setup.id)?.name}</b> ·{' '}
              {setup.error ||
                {
                  installing: '安装引擎和运行库',
                  checking: '检查引擎与设备',
                  downloading: '下载并校验权重',
                  planning: '计算启动方案',
                  failed: '准备中断',
                }[setup.stage]}
            </span>
            {setup.stage === 'failed' && setup.shared && (
              <button className="fh-text" onClick={() => setPanel('import')}>
                核对分享配置
              </button>
            )}
            {setup.stage === 'failed' && (
              <button className="fh-text" onClick={() => setPanel('doctor')}>
                环境诊断
              </button>
            )}
            {setup.stage === 'downloading' && (
              <button className="fh-text" onClick={viewQueue}>
                查看任务
              </button>
            )}
            <button
              className="fh-text"
              disabled={pending}
              title="保留已提交的安装和下载任务"
              onClick={() => void guidedStart()}
            >
              {preparing ? '取消自动启动' : '关闭'}
            </button>
          </div>
        )}
        {!blocked && errorMsg && (
          <div className="fh-alert">
            <CircleAlert />
            {errorMsg}
            {online && info?.error && !error && (
              <button className="fh-text" onClick={() => setPanel('doctor')}>
                环境诊断
              </button>
            )}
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
                  <h1>{canChat ? '今天想聊些什么？' : preparing || loading ? '正在准备模型' : '开始对话'}</h1>
                  <div className="fh-sub">
                    {canChat
                      ? model.name + ' 已就绪'
                      : preparing || loading
                        ? '模型就绪后即可发送消息。'
                        : ready
                          ? '当前模型暂不支持对话，请切换模型。'
                          : '先在模型库启动一个模型，再回来对话。'}
                  </div>
                  {!canChat && !preparing && !loading && (
                    <div className="fh-controls fh-center-actions">
                      <button className="fh-btn primary" onClick={() => go('library')}>
                        前往模型库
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
            {canChat || busy || loading || preparing
              ? composer
              : !!turns.length && (
                  <div className="fh-controls fh-center-actions">
                    <button className="fh-btn primary" onClick={() => go('library')}>
                      前往模型库启动模型
                      <ArrowRight />
                    </button>
                  </div>
                )}
          </>
        ) : (
          <div className="fh-scroll" key={page}>
            <div className="fh-container">
              {(page === 'library' || page === 'manage') && saved.error && (
                <div className="lib-warning" role="alert">
                  无法读取启动配置 · {saved.error}
                  <button className="fh-text" onClick={saved.reload}>
                    重试
                  </button>
                </div>
              )}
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
                  <Dashboard
                    info={info}
                    go={go}
                    replay={replay.task}
                    dismiss={replay.cancel}
                    racing={racing}
                  />
                </Suspense>
              ) : page === 'library' ? (
                <LibraryHome
                  info={info}
                  presets={saved.presets}
                  manage={manage}
                  start={startEntry}
                  configure={showLaunch}
                  stop={(m) => control('engine.stop', m)}
                  chat={() => go('chat')}
                  agents={() => go('agents')}
                  disabled={pending || busy || preparing || loading || !online}
                  queue={download}
                  planning={planning}
                  install={(model) => checkDownload({ model })}
                  online={online}
                  loaded={saved.loaded}
                  add={() => setPanel('addEntry')}
                  copy={({ model, preset }) => newEntry(model, preset)}
                  remove={confirmDeleteConfig}
                  media={mediaLibrary()}
                />
              ) : page === 'manage' ? (
                <Suspense fallback={null}>
                  <ModelManager
                    info={info}
                    tab={filter}
                    change={restrict}
                    folder={() => setPanel('storage')}
                    open={newEntry}
                    media={(model) => openMedia({ model, create: true })}
                    advice={advice}
                    refresh={refreshAdvice}
                    missing={unavailable}
                    forget={confirmDeleteConfig}
                    disabled={pending || !online}
                    control={control}
                    plan={(model, repair) => checkDownload({ model, repair })}
                    remove={askRemove}
                    launch={(m) => (m.supported ? startEntry({ model: m }) : checkDownload({ model: m }))}
                  />
                </Suspense>
              ) : (
                <>
                  <div className="fh-heading fh-runtime-heading">
                    <div>
                      <h1>运行管理</h1>
                      <p>管理模型进程、引擎和系统资源</p>
                    </div>
                    <button className="fh-btn" onClick={() => setPanel('doctor')}>
                      <Stethoscope />
                      环境诊断
                    </button>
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
                          <button
                            disabled={pending || busy || engine?.status === 'stopping'}
                            className="fh-btn"
                            onClick={() => control('engine.stop', active)}
                          >
                            {loading ? <LoaderCircle className="fh-spin" /> : <Square />}
                            {loading ? '取消启动' : engine?.attached ? '断开连接' : '停止模型'}
                          </button>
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
                            <button className="fh-text" onClick={() => go('chat')}>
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
                            '未安装 · 在模型库选择模型后可检查兼容版本'}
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
                      <b>模型库文件夹</b>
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
      {downloadCheck && info && (
        <Modal
          title={
            downloadCheck.repair
              ? '修复受管模型'
              : downloadCheck.model.status === 'installed'
                ? '安装推理引擎'
                : '确认下载方案'
          }
          close={() => checkDownload(undefined)}
        >
          <InstallPlan
            advice={advice}
            start={guidedStart}
            key={downloadCheck.model.id}
            includeDraft={downloadCheck.includeDraft}
            model={downloadCheck.model}
            info={info}
            repair={!!downloadCheck.repair}
            disabled={pending || !online}
            close={() => checkDownload(undefined)}
            runtime={() => {
              checkDownload(undefined)
              go('runtime')
            }}
            confirm={(op, m, options) => {
              checkDownload(undefined)
              viewQueue()
              void control(op, m, { options })
            }}
          />
        </Modal>
      )}
      {removeModel && (
        <Modal
          title={
            removeModel.imported
              ? '取消本地模型关联'
              : clearPartial(removeModel)
                ? '清除未完成的下载'
                : '移除模型权重'
          }
          close={() => askRemove(undefined)}
        >
          <p>
            {removeModel.name} · {format(removeModel.bytes)}
            {removeModel.id === 'fastq4-dflash2' && <small> · Qwen4 NVFP4 和 FP8 共用这份草稿</small>}
          </p>
          <p>
            {removeModel.imported
              ? '仅从 Hub 取消关联，原文件和聊天记录都会保留。'
              : '将移除这份模型。其他模型仍在使用的共享文件会保留，实际释放空间可能较少。会话、启动配置与外部目录均保留。'}
          </p>
          <div className="fh-controls">
            <button className="fh-btn" onClick={() => askRemove(undefined)}>
              取消
            </button>
            <button className="fh-btn primary" disabled={pending} onClick={() => removeWeight(removeModel)}>
              {removeModel.imported ? '确认取消关联' : '确认删除'}
            </button>
          </div>
        </Modal>
      )}
      {panel === 'models' && info && (
        <Modal title="选择模型" close={() => setPanel(null)}>
          <RunningModels info={info} close={() => setPanel(null)} library={() => go('library')} />
        </Modal>
      )}
      {panel === 'deletePreset' && toRemove && (
        <Modal title="移除启动项？" close={() => setPanel(null)}>
          <p>
            将移除「{'group' in toRemove ? toRemove.title : toRemove.name}」。模型文件和其他启动项都会保留。
          </p>
          <div className="fh-row">
            <button className="fh-btn" onClick={() => setPanel(null)}>
              取消
            </button>
            <button
              className="fh-btn primary"
              disabled={pending || !online}
              onClick={() => deleteConfig(toRemove)}
            >
              确认移除
            </button>
          </div>
        </Modal>
      )}
      {panel === 'confirmLaunch' && replacement && (
        <Modal title="切换启动项？" close={() => setPanel(null)}>
          <p>
            {active ? '将停止 ' + active.name + '，再' : '将'}使用「{replacement.preset?.name ?? '自动配置'}
            」启动 {replacement.model.name}。对话和 Agent 将共用新模型。
          </p>
          <div className="fh-row">
            <button className="fh-btn" onClick={() => setPanel(null)}>
              取消
            </button>
            <button
              className="fh-btn primary"
              disabled={pending || busy || !online || loading || preparing}
              onClick={() => control('engine.start', replacement.model, { quick: replacement })}
            >
              确认启动
            </button>
          </div>
        </Modal>
      )}
      {panel === 'doctor' && (
        <Modal title="环境诊断" close={() => setPanel(null)}>
          <Suspense fallback="正在读取系统信息…">
            <Doctor
              models={list.filter((m) => !(engine?.attached && m.id === engine.id))}
              initial={setup?.stage === 'failed' ? setup.id : undefined}
            />
          </Suspense>
        </Modal>
      )}
      {(panel === 'storage' || panel === 'external') && info && (
        <Modal title={panel === 'storage' ? '模型库文件夹' : '导入本地模型'} close={() => setPanel(null)}>
          <Suspense fallback={<p>正在读取文件夹…</p>}>
            <Storage
              importing={panel !== 'storage'}
              openMedia={(m) => openMedia({ model: m, create: true })}
              openImported={(next, id) => {
                const m = next.models.find((m) => m.id === id)
                if (m) newEntry(m)
                else manage('managed')
              }}
              info={info}
              refresh={(v) => {
                ++seq.current
                setInfo(v)
              }}
            />
          </Suspense>
        </Modal>
      )}
      {(panel === 'community' || reproducing) && info && (
        <Modal title="社区配置" hidden={reproducing} close={() => setPanel(null)}>
          <Suspense fallback={<p>正在读取实测记录…</p>}>
            <Community
              info={info}
              advice={advice}
              useCode={(entry) => {
                setReference(entry)
                setAutoMeasure(true)
                setPanel('reproduce')
              }}
            />
          </Suspense>
        </Modal>
      )}
      {(panel === 'import' || reproducing) && info && (
        <Modal
          title={reproducing ? '复现社区配置' : '导入分享码'}
          close={() => setPanel(reproducing ? 'community' : null)}
        >
          <Suspense fallback={<p>正在读取模型库…</p>}>
            <ShareImport
              text={reproducing ? (reference?.s.code ?? '') : shareText}
              measure={reproducing ? { enabled: autoMeasure, toggle: setAutoMeasure } : undefined}
              change={reproducing ? undefined : setShareText}
              back={reproducing ? () => setPanel('community') : undefined}
              advice={advice}
              refresh={refreshAdvice}
              start={guidedStart}
              close={() => setPanel(null)}
              info={info}
              busy={pending || busy || loading || !online}
              preview={configureLaunch}
              runtime={() => go('runtime')}
              download={(model, includeDraft) => {
                setPanel(null)
                checkDownload({ model, includeDraft })
              }}
            />
          </Suspense>
        </Modal>
      )}
      {panel === 'addEntry' && info && (
        <Modal title="新增启动项" close={() => setPanel(null)}>
          {pickModel()}
        </Modal>
      )}
      {panel === 'mediaEdit' && mediaEdit && info?.media && (
        <Modal title={mediaEdit.create ? '新增启动项' : '编辑启动项'} close={() => setPanel(null)}>
          <Suspense fallback={<p>正在读取配置…</p>}>
            <MediaEditor
              item={mediaEdit}
              models={info.media.models}
              online={online}
              refresh={updateMedia}
              close={() => go('library')}
            />
          </Suspense>
        </Modal>
      )}
      {(panel === 'textEdit' || panel === 'switch') && target && (
        <Modal
          title={panel === 'textEdit' ? (editing?.name ? '编辑启动项' : '新增启动项') : '启动设置'}
          close={() => setPanel(null)}
        >
          <Suspense fallback={<p>正在加载启动配置…</p>}>
            <LaunchPanel
              key={target.id}
              shared={shared}
              openResources={openResources}
              editing={editing}
              entryMode={panel === 'textEdit'}
              suggestedTitle={panel === 'textEdit' ? suggestedTitle : undefined}
              online={online && !pending}
              onSaved={(p) => {
                saved.update(p, editing?.name)
                if (panel === 'textEdit') {
                  if (editing?.name && engine?.preset === editing.name && engine.id === p.id && info) {
                    ++seq.current
                    setInfo({ ...info, engine: { ...engine, preset: p.name } })
                  }
                  go('library')
                } else setEditing(p)
              }}
              initial={
                editing?.options ??
                shared?.options ??
                (active?.id === target.id ? (engine?.options ?? { context: engine?.context }) : undefined)
              }
              model={target}
              active={active}
              disabled={busy || pending || preparing || loading || !online}
              onStart={(choice) =>
                control(choice || !active ? 'engine.start' : 'switch', target, { selection: choice })
              }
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
