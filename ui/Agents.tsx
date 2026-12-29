import { useState, useRef, useEffect, useLayoutEffect, useMemo, type ReactNode } from 'react'
import {
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  Check,
  ChevronDown,
  ChevronRight,
  CircleAlert,
  CodeXml,
  Download,
  FileCode2,
  FileText,
  Folder,
  FolderOpen,
  FolderPlus,
  GitBranch,
  History,
  Layers3,
  LoaderCircle,
  MoreHorizontal,
  PanelLeft,
  PanelRight,
  Paperclip,
  Pencil,
  Pin,
  Plus,
  RotateCcw,
  Search,
  ShieldCheck,
  Square,
  SquarePen,
  Terminal,
  Trash2,
  X,
  Archive,
  ArchiveRestore,
  ListChecks,
  FileDiff,
  FileDown,
  MessageSquare,
  GitFork,
} from 'lucide-react'
import { CopyButton } from './CopyButton'
import { ReasoningSelect } from './ReasoningSelect'
import Markdown from 'react-markdown'
import gfm from 'remark-gfm'
import { call, pollVisible, type AgentId, type AgentState, type StudioState, type AgentReport } from './api'
import {
  patches,
  ids,
  names,
  statuses,
  url,
  context,
  resumeId,
  harnessSource,
  branchSteps,
  message,
  size,
  time,
  bookKey,
  readBook,
  running,
  empty,
  drafts,
  folders,
  lastProject,
  keyFor,
  readFiles,
  safeFile,
  errorMessage,
  type Draft,
  type Thread,
  type Step,
  type Result,
  type FileData,
} from './agentThreads'
import { modelLabel } from './metrics'
import { RunningModels } from './Library'
import { AgentReview, Counts } from './AgentReview'
import { Updates } from './Updates'
import './agents.css'
import './native-agents.css'

function Mark({ id }: { id: AgentId }) {
  return (
    <span className={'ag-logo ' + id} aria-hidden="true">
      {id === 'fastagent' ? (
        <img width="32" src={new URL('./fastagent.svg?no-inline', import.meta.url).href} alt="" />
      ) : id === 'codex' ? (
        <svg
          viewBox="0 0 32 32"
          fill="none"
          stroke="currentColor"
          strokeWidth="2.3"
          strokeLinecap="round"
          strokeLinejoin="round"
        >
          <path d="M8 25a7 7 0 0 1-1-13 10 10 0 0 1 19 1 6.5 6.5 0 0 1-2 12Z" />
          <path d="m11 14 3 3-3 3m6 0h4" />
        </svg>
      ) : id === 'dsh' ? (
        <Layers3 />
      ) : (
        <Terminal />
      )}
    </span>
  )
}
function Modal({ title, close, children }: { title: string; close: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    const d = ref.current!
    d.showModal()
    return () => d.close()
  }, [])
  return (
    <dialog
      aria-label={title}
      className="ag-modal"
      ref={ref}
      onCancel={close}
      onClick={(e) => {
        if (e.target === ref.current) close()
      }}
    >
      <div className="ag-modal-content">
        <div className="ag-line">
          <h2>{title}</h2>
          <button className="fh-icon" aria-label="关闭" onClick={close}>
            <X />
          </button>
        </div>
        {children}
      </div>
    </dialog>
  )
}
const problem = (text: string) =>
  text ? (
    <div className="ag-error" role="alert">
      <CircleAlert />
      {text}
    </div>
  ) : null
const shortName = (name: string) => name.split('/').pop()
const duration = (r: { elapsed: number }) => (r.elapsed / 1000).toFixed(1) + ' 秒'

function useNode() {
  const [state, set] = useState<AgentState>()
  const [offline, disconnect] = useState(false)
  const [revision, bump] = useState(0)
  const refresh = () => bump((v) => v + 1)
  useEffect(() => {
    return pollVisible(
      (signal) => call('agent.state', null, signal),
      (s) => {
        set(s)
        disconnect(false)
        return s.current || s.webs?.some((w) => !w.path) || (s.web && !s.web.path) ? 450 : 2400
      },
      () => disconnect(true),
    )
  }, [revision])
  return { state, offline, refresh }
}
type NodeState = ReturnType<typeof useNode>
function Versions({ node, close, only }: { node: NodeState; close: () => void; only?: AgentId }) {
  const [error, fail] = useState('')
  const [pending, lock] = useState(false)
  const [install, track] = useState('')
  const { state, refresh } = node
  const job = state?.current
  const finished = state?.history.find((r) => r.id === install)
  const action = async (method: 'install' | 'select' | 'cancel', agent: AgentId, version: string) => {
    lock(true)
    fail('')
    try {
      if (method === 'cancel' && job) await call('agent.cancel', { id: job.id })
      if (method === 'install') track((await call('agent.install', { agent, version })).id)
      if (method === 'select') {
        await call('agent.select', { agent, version })
        track('')
      }
      refresh()
    } catch (e) {
      fail(errorMessage(e))
    } finally {
      lock(false)
    }
  }
  return (
    <Modal title="版本管理" close={close}>
      <p>切换 FastAgent 或 Harness 版本会关闭对应工作区，已保存的会话和项目会保留。</p>
      {problem(error || finished?.error || '')}
      {state?.agents
        .filter((a) => !only || a.id === only)
        .map((a) => (
          <section className="ag-releases" key={a.id}>
            <h2>
              <Mark id={a.id} />
              {a.name}
            </h2>
            {state.enabled && a.enabled === false && <small>缺少 Harness 运行组件。</small>}
            {a.enabled && a.can_install === false && <small>缺少升级组件，可使用已安装版本。</small>}
            {a.versions.map((v, i) => (
              <div className="ag-line" key={v.version}>
                <div>
                  v{v.version} {i === 0 && <small>推荐</small>}
                </div>
                {a.current === v.version ? (
                  <span className="ag-now">
                    <Check />
                    当前版本
                  </span>
                ) : job?.agent === a.id && job.version === v.version && job.kind === 'install' ? (
                  <button
                    className="fh-btn"
                    disabled={pending || job.status !== 'running'}
                    onClick={() => action('cancel', a.id, v.version)}
                  >
                    <LoaderCircle className="fh-spin" />
                    停止安装
                  </button>
                ) : (
                  <button
                    className="fh-btn"
                    disabled={
                      pending ||
                      !!job ||
                      !state.enabled ||
                      a.enabled === false ||
                      (!v.installed && a.can_install === false) ||
                      node.offline ||
                      (state.webs?.some((w) => w.busy) ?? state.web?.busy)
                    }
                    onClick={() => action(v.installed ? 'select' : 'install', a.id, v.version)}
                  >
                    {v.installed ? <RotateCcw /> : <Download />}
                    {v.installed ? '切换' : '安装'}
                  </button>
                )}
              </div>
            ))}
          </section>
        ))}
      {job?.kind === 'run' && <small>任务进行中，完成后可切换版本。</small>}
      {!state?.enabled && <small>请在 Linux 上配置 Agent 运行目录。</small>}
    </Modal>
  )
}
function Recent({ node, only, open }: { node: NodeState; only?: AgentId; open: (r: AgentReport) => void }) {
  const { state } = node
  const list = [...(state?.current ? [state.current] : []), ...(state?.history ?? [])].filter(
    (r) => r.kind === 'run' && (!only || r.agent === only),
  )
  return (
    <div className="ag-recent">
      {list.length ? (
        list.map((r) => (
          <button key={r.id} onClick={() => open(r)}>
            <Mark id={r.agent} />
            <div>
              <strong>{r.title}</strong>
              <small>
                {names[r.agent]} · {time(r.started)}
                {r.elapsed ? ' · ' + duration(r) : ''}
              </small>
            </div>
            <span>{statuses[r.status]}</span>
            <ChevronRight />
          </button>
        ))
      ) : (
        <p>这里会显示最近运行的任务。</p>
      )}
    </div>
  )
}
function ModelUsage({ usage }: { usage: AgentReport['usage'] }) {
  if (!usage?.calls) return null
  return (
    <details className="ag-usage">
      <summary>
        模型调用 {usage.calls} 次 · 推理 {(usage.elapsed_ms / 1000).toFixed(2)} 秒
      </summary>
      <span>
        输入 {usage.prompt.toLocaleString()} · 缓存命中 {usage.cached.toLocaleString()} · 输出{' '}
        {usage.tokens.toLocaleString()} tokens{usage.failed ? ' · 失败 ' + usage.failed + ' 次' : ''}
      </span>
    </details>
  )
}

function JobView({ job, node, close }: { job: AgentReport; node: NodeState; close: () => void }) {
  const [report, set] = useState<Result>()
  const [error, fail] = useState('')
  useEffect(() => {
    return pollVisible(
      (signal) => call('agent.read', { id: job.id }, signal),
      (r) => {
        set(r)
        if (running(r)) return 280
      },
      (e) => {
        fail(errorMessage(e))
        return false
      },
    )
  }, [job.id])
  return (
    <Modal title={names[job.agent] + ' · v' + job.version} close={close}>
      <strong>{job.title}</strong>
      {problem(error || report?.error || '')}
      {report && (
        <>
          <small>
            {statuses[report.status]} · {time(report.started)}{' '}
            {report.elapsed ? ' · ' + duration(report) : ''}
          </small>
          <ModelUsage usage={report.usage} />
          {report.text && <Answer text={report.text} />}
          {running(report) && (
            <button
              className="fh-btn"
              onClick={() =>
                call('agent.cancel', { id: job.id })
                  .then(node.refresh)
                  .catch((e) => fail(errorMessage(e)))
              }
            >
              停止任务
            </button>
          )}
        </>
      )}
    </Modal>
  )
}

const mediaTools: Record<string, string> = {
  'image.generate': '文生图',
  'image.edit': '图片编辑',
  'video.generate': '文生视频',
  'video.animate': '图生视频',
  'world.create': '创建世界',
  'world.move': '连续移动',
}

function MediaCatalog({ media }: { media: NonNullable<AgentState['fastplugin']> }) {
  const note = {
    disabled: '在模型库启动图片或视频模型，FastAgent 将自动接入媒体工具。',
    no_host: '请先在 Linux 上配置 Agent 运行目录。',
    no_agent: '请安装支持 FastPlugin 的 FastAgent。',
    upgrade: '请在「管理 Agent 版本」安装 FastAgent 的推荐版本并切换到该版本。',
    invalid: '媒体工具不可用，请检查 FastPlugin 配置和 Node.js。',
    configured: '已配置。请运行环境诊断检查在线工具，使用 FastAgent 时需开启写入权限。',
  }[media.status]
  return (
    <details className="fh-plugins">
      <summary>
        FastPlugin · {media.catalog.length} 个媒体引擎
        {media.status === 'disabled'
          ? ' · 未启用'
          : media.status === 'configured'
            ? ' · 已配置'
            : ' · 需处理'}
      </summary>
      <p>
        {media.managed?.error ||
          (media.managed?.status === 'configured' && media.managed.tools.length
            ? 'FastAgent 可用工具 · ' +
              media.managed.tools.map((t) => mediaTools[t.replace('_', '.')] || t).join('、')
            : note)}
      </p>
      {media.catalog.map((m) => (
        <div key={m.engine} className="fh-detail">
          <b>{m.name}</b>
          <span>
            {m.model} · {m.capabilities.map((c) => mediaTools[c] ?? c).join('、')}
          </span>
        </div>
      ))}
      <small>以上为兼容清单。媒体服务独立部署，实际可用工具受授权和路由限制。</small>
    </details>
  )
}

export function UpdateCenter({ info }: { info: StudioState }) {
  const node = useNode()
  const [versions, show] = useState(false)
  const agents = node.state?.agents ?? []
  const changes = agents.filter((a) => a.enabled !== false && a.current !== a.versions[0]?.version).length
  return (
    <section className="fh-card fh-run">
      <div className="fh-row">
        <h2>
          <GitBranch />
          更新中心
        </h2>
        <button className="fh-btn" onClick={() => show(true)}>
          管理 Agent 版本
        </button>
      </div>
      <div className="fh-detail">
        <b>平台与引擎</b>
        <span>
          FastLLM Hub v{info.version} · {info.models.some((m) => m.supported) ? '引擎已配置' : '未配置引擎'} ·
          <a href="https://fastllm.com.cn" target="_blank" rel="noreferrer">
            fastllm.com.cn
          </a>
        </span>
      </div>
      <div className="fh-detail">
        <b>模型权重</b>
        <span>
          {info.models.filter((m) => m.status === 'installed').length} / {info.models.length} 套已安装 ·
          在模型库管理
        </span>
      </div>
      <Updates idle={info.engine.status === 'idle'} />
      {node.state?.fastplugin && <MediaCatalog media={node.state.fastplugin} />}
      {agents.map((a) => (
        <div className="fh-detail" key={a.id}>
          <b>{a.name}</b>
          <span>
            {a.current ? 'v' + a.current : '未安装'}
            {a.id === 'fastagent' &&
              a.current &&
              (node.state?.browser_installed
                ? ' · 已安装浏览器'
                : ' · 可执行 fastllm-hub agent browser install')}
            {a.current === a.versions[0]?.version ? ' · 当前推荐版本' : ' · 推荐 v' + a.versions[0]?.version}
          </span>
        </div>
      ))}
      <small>
        {node.offline
          ? '当前无法读取版本信息'
          : !node.state
            ? '正在读取版本…'
            : !node.state.enabled
              ? '尚未配置 Agent 运行目录'
              : changes
                ? changes + ' 个 Agent 可安装或切换至推荐版本'
                : '已使用本机清单中的全部推荐版本'}
      </small>
      {versions && <Versions node={node} close={() => show(false)} />}
    </section>
  )
}
export function AgentHome() {
  const node = useNode()
  const { state } = node
  const [versions, show] = useState(false)
  const [job, view] = useState<AgentReport>()
  return (
    <div className="ag-home">
      <div className="fh-heading">
        <div>
          <h1>Agent 工作台</h1>
          <p>选择工作区，继续之前的项目或开始新任务。</p>
        </div>
        <button className="fh-btn" onClick={() => show(true)}>
          <GitBranch />
          版本管理
        </button>
      </div>
      {problem(
        node.offline
          ? '暂时无法读取 Agent 状态，正在重试。'
          : state && !state.enabled
            ? '尚未配置 Agent。请在运行 Hub 的 Linux 系统上配置 Agent 运行目录。'
            : '',
      )}
      <div className="ag-cards">
        {ids.map((id) => {
          const agent = state?.agents.find((a) => a.id === id)
          const count =
            id === 'fastagent' || id === 'dsh' ? 0 : readBook(id).threads.filter((t) => !t.archived).length
          return (
            <a className={'ag-card ' + id} href={url(id)} key={id}>
              <div className="ag-line">
                <Mark id={id} />
                <ArrowRight />
              </div>
              <strong>{names[id]}</strong>
              <div className="ag-line">
                <small>{!state ? '连接中…' : agent?.current ? 'v' + agent.current : '未安装'}</small>
                <span>
                  {state?.current?.agent === id
                    ? statuses[state.current.status]
                    : id === 'fastagent'
                      ? '原生工作区'
                      : id === 'dsh'
                        ? '官方工作区'
                        : count
                          ? count + ' 个会话'
                          : '进入工作区'}
                </span>
              </div>
            </a>
          )
        })}
      </div>
      <h2>
        <History />
        近期任务
      </h2>
      <Recent node={node} open={view} />
      <small>各客户端共享最近 16 条任务。FastAgent、Harness 会话和 Codex 线程由 Hub 保存。</small>
      {versions && <Versions node={node} close={() => show(false)} />}
      {job && <JobView job={job} node={node} close={() => view(undefined)} />}
    </div>
  )
}
function Answer({ text }: { text: string }) {
  return (
    <div className="fh-markdown ag-answer">
      <Markdown
        remarkPlugins={[gfm]}
        components={{
          img: ({ alt }) => <span>{alt}</span>,
          a: ({ children }) => <span>{children}</span>,
          pre: ({ children }) => (
            <div className="ag-code">
              <pre>{children}</pre>
            </div>
          ),
          code: ({ className, children }) => {
            const lang = className?.replace('language-', '')
            const raw = String(children)
            if (!lang && !raw.includes('\n')) return <code>{children}</code>
            return (
              <code>
                <span className="ag-line ag-code-head">
                  {lang || 'text'}
                  <CopyButton value={raw} />
                </span>
                {raw
                  .trimEnd()
                  .split('\n')
                  .map((line, i) => (
                    <span
                      className={
                        lang === 'diff' && /^[+-]/.test(line)
                          ? line.startsWith('+')
                            ? 'ag-ins'
                            : 'ag-del'
                          : ''
                      }
                      key={i}
                    >
                      {line + '\n'}
                    </span>
                  ))}
              </code>
            )
          },
        }}
      >
        {text}
      </Markdown>
    </div>
  )
}
const harnessExamples = [
  { label: '审阅代码', icon: CodeXml, text: '审阅所附代码，按优先级列出潜在问题并给出修改建议。' },
  {
    label: '制定计划',
    icon: ListChecks,
    text: '为下面的需求制定实现计划，列出关键步骤、风险与验收标准。\n',
  },
  {
    label: '编写测试',
    icon: FileCode2,
    text: '根据所附代码编写可运行的单元测试，覆盖正常、边界和异常情况。',
  },
  {
    label: '生成补丁',
    icon: FileDiff,
    text: '基于附件，用 diff 代码块给出最小补丁，包含 --- a/文件、+++ b/文件 和 @@ 行号 @@，然后解释修改。需求如下。\n',
  },
]
type Panel =
  | 'versions'
  | 'switch'
  | 'search'
  | 'archive'
  | 'recent'
  | 'project'
  | 'files'
  | 'history'
  | 'rename'
  | 'delete'
  | 'model'
  | 'access'
  | 'folder'
  | 'remove'
type Props = {
  id: AgentId
  threadId: string
  go: (p: 'agents' | 'library' | 'runtime') => void
  info: StudioState
  chatBusy: boolean
}
export function Agents(props: Props) {
  const [classic, setClassic] = useState(false)
  if (props.id === 'fastagent' || (props.id === 'dsh' && !props.threadId && !classic))
    return <AgentStudio {...props} classic={() => setClassic(true)} />
  return (
    <ChatWorkspace
      {...props}
      native={() => {
        setClassic(false)
        location.hash = url('dsh')
      }}
    />
  )
}

function AgentStudio({ id, info, go, classic }: Props & { classic: () => void }) {
  const node = useNode()
  const { state, offline, refresh } = node
  const type = id === 'fastagent' ? 'fastagent' : 'dsh'
  const web = state?.webs?.find((w) => w.agent === type) ??
    ((state?.web?.agent ?? 'dsh') === type ? state?.web : null)
  const src = web ? harnessSource({ web, surface_port: state?.surface_port }) : ''
  const [versions, show] = useState(false)
  const [modelsOpen, showModels] = useState(false)
  const [error, fail] = useState('')
  const [pending, lock] = useState(false)
  const attempted = useRef('')
  const { id: model, context, protocols, status } = info.engine
  const selection = state?.agents.find((a) => a.id === type)
  const version = selection?.current
  const withMedia = type === 'fastagent' && !!state?.fastplugin?.managed?.active
  const key = JSON.stringify([model, version, withMedia])
  const reason = offline
    ? '无法连接 Agent 服务'
    : !state
      ? '正在读取 Agent 状态…'
      : !state.enabled
        ? '请在运行 Hub 的 Linux 系统上配置 Agent 运行目录。'
        : !version
          ? '请先安装 ' + names[type] + '。'
          : selection?.enabled === false
            ? '缺少 Harness 运行组件，请检查安装包。'
            : !model || status !== 'ready'
              ? '请先启动模型。'
              : (context ?? 0) < 4096 || (protocols && !protocols.includes('messages'))
                ? '请选择支持 Messages 且上下文至少为 4096 的模型。'
                : state.current
                  ? '正在等待当前任务结束…'
                  : ''
  async function toggle() {
    if (!model || !version || pending) return
    attempted.current = key
    fail('')
    lock(true)
    try {
      if (web) await call('agent.web.close', { id: web.id })
      else await call('agent.web.open', { agent: type, model, version })
    } catch (e) {
      fail(errorMessage(e))
    } finally {
      lock(false)
      refresh()
    }
  }
  useEffect(() => {
    if (web) attempted.current = JSON.stringify([web.model, web.version, withMedia])
    else if (!pending && !reason && attempted.current !== key) void toggle()
  })
  return (
    <div className="fh ag-harness">
      <div className="harness-bar">
        <button onClick={() => go('agents')}>
          <ArrowLeft /> FastLLM Hub
        </button>
        <strong>{names[type]}</strong>
        {type === 'fastagent' &&
          state?.fastplugin?.managed?.status === 'configured' &&
          !!state.fastplugin.managed.tools.length && (
            <span className="md-agent-tools" title="在审阅或自动模式下描述需要生成的内容">
              {[
                state.fastplugin.managed.tools.includes('image_generate') && '图片',
                state.fastplugin.managed.tools.includes('video_generate') && '视频',
              ]
                .filter(Boolean)
                .join(' · ')}
              工具已接入
            </span>
          )}
        <button className="harness-model" aria-label="选择模型" onClick={() => showModels(true)}>
          {status === 'ready' ? info.models.find((m) => m.id === model)?.name : '选择模型'}
        </button>
        {type === 'dsh' && (
          <button onClick={classic}>
            <History />
            旧版会话
          </button>
        )}
        <button onClick={() => show(true)}>
          <Layers3 />
          {version ? 'v' + version : '版本管理'}
        </button>
        {web && (
          <button
            disabled={pending || web.busy}
            onClick={toggle}
            title={web.busy ? '请先停止任务' : '停止当前工作区'}
            aria-label="停止工作区"
          >
            <Square />
          </button>
        )}
      </div>
      {error && src && problem(error)}
      {src ? (
        <iframe title={names[type]} referrerPolicy="no-referrer" src={src} key={src} />
      ) : (
        <div className="harness-start">
          <Mark id={type} />
          <h2>{names[type]}</h2>
          <span role="status">
            {error || reason || (web || pending ? '正在启动官方工作区…' : '工作区已停止')}
          </span>
          {!!state?.enabled &&
            !pending &&
            !offline &&
            !web &&
            (!version ? (
              <button className="fh-btn primary" onClick={() => show(true)}>
                管理版本
              </button>
            ) : reason && !state.current ? (
              <button className="fh-btn primary" onClick={() => go('library')}>
                前往模型库
              </button>
            ) : (
              !reason && (
                <button className="fh-btn primary" onClick={toggle}>
                  启动工作区
                </button>
              )
            ))}
        </div>
      )}
      {modelsOpen && (
        <Modal title="选择模型" close={() => showModels(false)}>
          <RunningModels info={info} close={() => showModels(false)} library={() => go('library')} />
        </Modal>
      )}
      {versions && <Versions node={node} only={type} close={() => show(false)} />}
    </div>
  )
}

function ChatWorkspace({ id, threadId, go, info, chatBusy, native }: Props & { native: () => void }) {
  const node = useNode(),
    { state, refresh } = node
  const agent = state?.agents.find((a) => a.id === id)
  const [book, save] = useState(() => readBook(id))
  const [cached, cache] = useState(() => lastProject.get(id) || '')
  const thread = book.threads.find((t) => t.id === threadId)
  const project = thread?.project ?? cached
  const [chosen, choose] = useState('')
  const workspace = thread ? thread.workspace || '' : chosen
  const workspaces = id === 'dsh' ? null : state?.workspaces
  function selectWorkspace(name: string) {
    if (name === workspace) {
      change()
      return
    }
    choose(name)
    if (thread) open(undefined, '')
    else change()
  }
  async function createWorkspace() {
    const name = query.trim()
    if (!name || pending) return
    lock(true)
    try {
      await call('agent.workspace.create', { name })
      refresh()
      selectWorkspace(name)
    } catch (e) {
      fail(errorMessage(e))
    } finally {
      lock(false)
    }
  }
  const draftKey = keyFor(id, thread?.id ?? '', project)
  const [, redraw] = useState(0)
  const draft = drafts.get(draftKey) ?? empty()
  const write = (patch: Partial<Draft>) => {
    redraw((n) => n + 1)
    drafts.set(draftKey, { ...(drafts.get(draftKey) ?? empty()), ...patch })
  }
  const [error, fail] = useState(''),
    [storageError, warn] = useState('')
  const [panel, show] = useState<Panel>(),
    [query, search] = useState('')
  const [target, inspect] = useState<Thread>()
  const [file, preview] = useState<FileData>()

  const [closed, fold] = useState<string[]>([])
  const [compact, collapse] = useState(false)
  const [drawer, drawerOpen] = useState(false)
  const [right, details] = useState(false)
  const [review, showReview] = useState('')
  const changes = useMemo(
    () => new Map(thread?.steps.filter((s) => s.status === 'done').map((s) => [s.job, patches(s.text)])),
    [thread],
  )
  const patch = changes.get(review)
  const latest = thread?.steps
    .slice()
    .reverse()
    .find((s) => changes.get(s.job)?.length)
  const [pending, lock] = useState(false)
  const [job, view] = useState<AgentReport>()
  const fileInput = useRef<HTMLInputElement>(null),
    folderInput = useRef<HTMLInputElement>(null)
  const field = useRef<HTMLTextAreaElement>(null)
  const feed = useRef<HTMLDivElement>(null),
    pin = useRef(true)
  const [away, setAway] = useState(false)
  const [live, display] = useState<Result>()
  const active = info.models.find((m) => m.id === info.engine.id)
  const ready = info.engine.status === 'ready'
  const efforts = ready && (id === 'codex' || id === 'opencode') ? info.engine.reasoning_efforts ?? [] : []
  const effort = efforts.find((value) => active && value === book.efforts?.[active.id])
  const local = book.threads.find((t) => running(t.steps.at(-1)))
  const jobId = local?.steps.at(-1)?.job
  const sending = !!jobId || !!state?.current || pending
  const last = thread?.steps.at(-1)
  const current = running(last) && last?.job === jobId
  const [elapsed, clock] = useState(0)
  const files = folders.get(id + '/' + project)
  const contextFiles = useMemo(() => {
    const map = new Map<string, FileData>()
    for (const step of thread?.steps ?? []) for (const f of step.files) map.set(f.name, f)
    for (const f of draft.files) map.set(f.name, f)
    return [...map.values()]
  }, [thread, draft.files])
  const text = message(draft)
  const bytes = size(text)
  const nativeThread =
    id === 'codex' ? resumeId(thread?.steps ?? [], active?.id, agent?.current ?? undefined) : undefined
  const { turns, omitted } = useMemo(
    () =>
      nativeThread ? { turns: [], omitted: 0 } : context(thread?.steps ?? [], text, info.engine.context ?? 0),
    [nativeThread, thread, text, info.engine.context],
  )
  const route = { fastagent: 'messages', codex: 'responses', dsh: 'messages', opencode: 'chat/completions' }[
    id
  ]
  const reason = node.offline
    ? '无法连接 Agent 服务'
    : !state
      ? '正在连接…'
      : !state.enabled
        ? '请在运行 Hub 的 Linux 系统上配置 Agent 运行目录。'
        : agent?.enabled === false
          ? '缺少 Agent 运行组件，请检查安装包。'
          : !ready
            ? '请先启动模型'
            : info.engine.protocols && !info.engine.protocols.includes(route)
              ? active?.engine + ' 未提供 /v1/' + route + '，请切换模型。'
              : !agent?.current
                ? '请先安装 ' + names[id]
                : (info.engine.context ?? 0) < 4096
                  ? '请将模型上下文调到 4096 或更高。'
                  : chatBusy
                    ? '模型正在生成对话。'
                    : bytes > 32768 || size(JSON.stringify(text)) > 64000
                      ? '内容超过 32 KiB 或请求大小限制，请减少正文或附件。'
                      : ''
  function change(p?: Panel, t?: Thread) {
    show(p)
    inspect(t)
    search(p === 'rename' ? (t?.title ?? '') : '')
    fail('')
  }
  function open(t?: Thread, p = t?.project ?? project) {
    cache(p)
    lastProject.set(id, p)
    const hash = url(id, t?.id)
    if (location.hash !== hash) {
      history.pushState(null, '', hash)
      window.dispatchEvent(new Event('hashchange'))
    }
    drawerOpen(false)
    change()
    details(false)
    pin.current = true
    setTimeout(() => field.current?.focus(), 30)
  }
  function modify(key: string, patch: Partial<Thread>) {
    save((b) => ({ ...b, threads: b.threads.map((t) => (t.id === key ? { ...t, ...patch } : t)) }))
    change()
  }
  useEffect(() => {
    try {
      localStorage.setItem(bookKey(id), JSON.stringify(book))
      warn('')
    } catch {
      warn('本机存储空间不足，新消息仅保留在当前页面。请导出并清理旧会话。')
    }
  }, [book, id])
  useEffect(() => {
    function close(e: KeyboardEvent) {
      if (e.key === 'Escape' && !panel && !file && !job) {
        drawerOpen(false)
        details(false)
        showReview('')
      }
      if (panel || file || job) return
      if (e.ctrlKey || e.metaKey) {
        if (e.key === 'k') {
          e.preventDefault()
          change('search')
        }
        if (e.key.toLowerCase() === 'o' && e.shiftKey) {
          e.preventDefault()
          open()
        }
        if (e.key === 'b') {
          e.preventDefault()
          collapse((x) => !x)
        }
      }
    }
    document.addEventListener('keydown', close)
    return () => document.removeEventListener('keydown', close)
  })
  useEffect(() => {
    if (!jobId) return
    function finish(r?: Result) {
      save((b) => ({
        ...b,
        threads: b.threads.map((t) => {
          const last = t.steps.at(-1)
          if (!last || last.job !== jobId) return t
          const next: Step = {
            ...last,
            status: r?.status ?? 'failed',
            text: r?.text ?? '',
            usage: r?.usage,
            thread: r?.thread,
            tools: r?.tools,
            tokens: r?.tokens ?? 0,
            elapsed: r?.elapsed ?? 0,
            error: r ? r.error : 'Hub 已重启或任务记录已过期，请重试。',
          }
          return { ...t, steps: [...t.steps.slice(0, -1), next] }
        }),
      }))
      display(undefined)
      refresh()
    }
    return pollVisible(
      (signal) => call('agent.read', { id: jobId }, signal),
      (result) => {
        if (!running(result)) return finish(result)
        display(result)
        clock(Date.now())
        return 135
      },
      (e) => {
        if (errorMessage(e).includes('找不到任务')) {
          finish()
          return false
        }
      },
    )
  }, [jobId])
  useLayoutEffect(() => {
    if (field.current) {
      field.current.style.height = 'auto'
      field.current.style.height = Math.min(195, field.current.scrollHeight) + 'px'
    }
  }, [draft.prompt, threadId])
  useLayoutEffect(() => {
    pin.current = true
    showReview('')
    setAway(false)
    fail('')
    drawerOpen(false)
    if (feed.current) feed.current.scrollTop = feed.current.scrollHeight
  }, [threadId])
  useLayoutEffect(() => {
    if (pin.current && feed.current) feed.current.scrollTop = feed.current.scrollHeight
  }, [thread, live?.text])
  async function send() {
    if (reason || sending || !active || !agent?.current || !draft.prompt.trim() || thread?.archived) return
    lock(true)
    fail('')
    try {
      const { id: key } = await call('agent.run', {
        agent: id,
        version: agent.current,
        model: active.id,
        prompt: text,
        reasoning_effort: effort,
        workspace: workspace || undefined,
        ...(nativeThread ? { thread: nativeThread } : { history: turns }),
      })
      const step: Step = {
        ...draft,
        job: key,
        status: 'running',
        text: '',
        tokens: 0,
        error: null,
        elapsed: 0,
        version: agent.current,
        model: active.id,
      }
      const next: Thread = {
        id: thread?.id ?? crypto.randomUUID(),
        project,
        workspace: workspace || undefined,
        title: draft.prompt.trim().split('\n')[0].slice(0, 52),
        ...thread,
        at: Date.now(),
        steps: [...(thread?.steps ?? []), step],
      }
      save((b) => ({ ...b, threads: [next, ...b.threads.filter((t) => t.id !== next.id)] }))
      pin.current = true
      write(empty())
      drafts.delete(draftKey)
      clock(Date.now())
      refresh()
      if (!thread) open(next)
    } catch (e) {
      fail(errorMessage(e))
    } finally {
      lock(false)
    }
  }
  async function stop() {
    if (!jobId) return
    try {
      display(await call('agent.cancel', { id: jobId }).then((r) => ({ ...r, text: live?.text ?? '' })))
      refresh()
    } catch (e) {
      fail(errorMessage(e))
    }
  }
  async function add(input: File[]) {
    if (!input.length) return
    try {
      const files = await readFiles(input, draft.files)
      write({ files })
      change()
      field.current?.focus()
    } catch (e) {
      fail(e instanceof TypeError ? '请选择 UTF-8 文本文件。' : errorMessage(e))
    }
  }
  function addProject(p: string, input?: File[]) {
    if (!p.trim()) return
    p = p.trim()
    if (input)
      folders.set(
        id + '/' + p,
        input.filter((f) => safeFile(f) && f.size > 0 && f.size <= 32768),
      )
    save((b) => (b.projects.includes(p) ? b : { ...b, projects: [p, ...b.projects] }))
    open(undefined, p)
  }
  function removeProject() {
    folders.delete(id + '/' + project)
    save((b) => ({
      ...b,
      projects: b.projects.filter((p) => p !== project),
      threads: b.threads.map((t) => (t.project === project ? { ...t, project: '' } : t)),
    }))
    open(undefined, '')
  }
  function fork(t: Thread, n: number) {
    const clone: Thread = {
      ...t,
      id: crypto.randomUUID(),
      title: t.title + ' · 分支',
      archived: false,
      pin: false,
      steps: branchSteps(t.steps, n),
      at: Date.now(),
    }
    save((b) => ({ ...b, threads: [clone, ...b.threads] }))
    open(clone)
  }
  function exportThread(t: Thread) {
    const text = t.steps
      .map((s) => '## 你\n\n' + s.prompt + '\n\n## ' + names[id] + ' · ' + s.version + '\n\n' + s.text)
      .join('\n\n')
    const a = document.createElement('a')
    a.href = URL.createObjectURL(new Blob([text], { type: 'text/markdown' }))
    a.download = names[id] + '-' + t.id.slice(0, 8) + '.md'
    a.click()
    setTimeout(() => URL.revokeObjectURL(a.href), 1000)
  }
  const visible = book.threads.filter((t) => !t.archived)
  const groups = [...book.projects, '']
  const banner =
    error || storageError || ((!ready || !agent?.current) && state?.enabled && !node.offline ? '' : reason)
  const isNew = !thread
  const fileLabel = (f: FileData, i: number, del = false) => (
    <span key={i} className="ag-file">
      <button onClick={() => preview(f)} title={f.name}>
        <FileText />
        {shortName(f.name)}
      </button>
      {del && (
        <button
          aria-label={'移除 ' + shortName(f.name)}
          onClick={() => write({ files: draft.files.filter((v) => v !== f) })}
        >
          <X />
        </button>
      )}
    </span>
  )
  const threadRow = (t: Thread) => (
    <div key={t.id} className={'ag-thread ' + (t === thread ? 'chosen' : '')}>
      <button title={t.title} onClick={() => open(t)}>
        <span>{t.title}</span>
        {running(t.steps.at(-1)) ? <LoaderCircle className="fh-spin" /> : <small>{time(t.at)}</small>}
      </button>
      <button className="fh-icon" aria-label={t.title + ' 的更多操作'} onClick={() => change('history', t)}>
        <MoreHorizontal />
      </button>
    </div>
  )
  const scrollEnd = () => {
    if (feed.current) feed.current.scrollTop = feed.current.scrollHeight
    pin.current = true
    setAway(false)
  }
  const run = !!current && !!jobId
  const disabled = !!reason || sending || !draft.prompt.trim()
  const composer = (
    <div className="ag-compose-wrap">
      {away && (
        <button className="ag-bottom" aria-label="跳到最新消息" onClick={scrollEnd}>
          <ChevronDown />
        </button>
      )}
      {problem(banner)}
      {!nativeThread && omitted > 0 && (
        <small className="ag-notice">上下文有限，已省略最早的 {omitted} 轮对话。</small>
      )}
      {!run && sending && (
        <button
          className="ag-notice"
          onClick={() => (local ? open(local) : state?.current && view(state.current))}
        >
          <LoaderCircle className="fh-spin" />
          {local?.title ?? state?.current?.title ?? '正在提交'}
          <ChevronRight />
        </button>
      )}
      {thread?.archived ? (
        <button className="fh-btn" onClick={() => modify(thread.id, { archived: false })}>
          <ArchiveRestore />
          恢复会话以继续
        </button>
      ) : (
        <div
          className="ag-composer"
          onDragOver={(e) => e.preventDefault()}
          onDrop={(e) => {
            e.preventDefault()
            void add([...e.dataTransfer.files])
          }}
        >
          {!!draft.files.length && (
            <div className="ag-files">{draft.files.map((f, i) => fileLabel(f, i, true))}</div>
          )}
          <textarea
            aria-label="输入任务"
            autoFocus
            ref={field}
            rows={isNew ? 2 : 1}
            placeholder={
              files?.length
                ? '输入 @ 引用项目文件，Enter 发送'
                : isNew
                  ? '描述任务，或拖入代码和文档…'
                  : '提出后续问题…'
            }
            value={draft.prompt}
            onChange={(e) => write({ prompt: e.target.value })}
            onPaste={(e) => {
              if (e.clipboardData.files.length) {
                e.preventDefault()
                void add([...e.clipboardData.files])
              }
            }}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing) return
              if (e.key === 'Enter' && !e.shiftKey) {
                e.preventDefault()
                void send()
              }
              if (
                e.key === '@' &&
                files?.length &&
                /(^|\s)$/.test(draft.prompt.slice(0, e.currentTarget.selectionStart))
              ) {
                e.preventDefault()
                change('files')
              }
            }}
          />
          <div className="ag-line ag-tools">
            <div>
              <button
                className="fh-icon"
                title="添加附件"
                aria-label="添加附件"
                onClick={() => fileInput.current?.click()}
              >
                <Plus />
              </button>
              <button
                title="项目文件"
                aria-label="项目文件"
                className="fh-icon"
                onClick={() => change(files?.length ? 'files' : 'folder')}
              >
                <Paperclip />
              </button>
              <button
                className="ag-mode"
                onClick={() => change('access')}
                title={workspace ? '可读写 /workspace/' + workspace : '访问权限'}
              >
                {workspace ? <FolderOpen /> : <ShieldCheck />}
                {workspace
                  ? workspace.length > 14
                    ? workspace.slice(0, 12) + '…'
                    : workspace
                  : workspaces
                    ? '选择工作区'
                    : '只读'}
                <ChevronDown />
              </button>
            </div>
            <div>
              <button className="ag-mode ag-engine" aria-label="选择模型" onClick={() => change('model')}>
                <span>{ready ? active?.name : '选择模型'}</span>
                <ChevronDown />
              </button>
              {run ? (
                <button
                  className="ag-send"
                  aria-label="停止任务"
                  onClick={stop}
                  disabled={live?.status === 'cancelling'}
                >
                  <Square fill="currentColor" />
                </button>
              ) : !ready ? (
                <button className="ag-start" onClick={() => go('library')}>
                  模型库
                </button>
              ) : agent && !agent.current ? (
                <button className="ag-start" onClick={() => change('versions')}>
                  安装
                </button>
              ) : (
                <button
                  className="ag-send"
                  aria-label="发送任务"
                  title="发送任务"
                  disabled={disabled}
                  onClick={send}
                >
                  <ArrowUp />
                </button>
              )}
            </div>
          </div>
        </div>
      )}
      <div className="ag-line ag-caption">
        <button title="选择项目" onClick={() => change('project')}>
          <FolderOpen />
          <span>{project || (id === 'codex' ? '本地' : '未分组')}</span>
          <ChevronDown />
        </button>
        <span>
          {bytes
            ? (bytes < 102 ? bytes + ' B' : (bytes / 1024).toFixed(1) + ' KiB') + ' / 32 KiB'
            : (info.engine.context ?? 0) / 1024 + 'K 上下文'}{' '}
          · {ready ? '本地推理' : '模型未启动'}
        </span>
      </div>
    </div>
  )
  return (
    <div className={'fh ag-app ' + id + (compact ? ' ag-compact' : '') + (drawer ? ' ag-drawer' : '')}>
      <input
        ref={fileInput}
        type="file"
        hidden
        multiple
        onChange={(e) => {
          void add([...(e.target.files ?? [])])
          e.target.value = ''
        }}
      />
      <input
        ref={folderInput}
        type="file"
        hidden
        multiple
        {...{ webkitdirectory: '' }}
        onChange={(e) => {
          const fs = [...(e.target.files ?? [])]
          if (fs.length) addProject(fs[0].webkitRelativePath.split('/')[0] || '本地文件夹', fs)
          e.target.value = ''
        }}
      />
      {drawer && <button aria-label="关闭侧栏" className="ag-scrim" onClick={() => drawerOpen(false)} />}
      <div className="ag-side">
        {id === 'dsh' && (
          <button className="fh-btn" onClick={native}>
            <ArrowRight />
            打开官方工作区
          </button>
        )}
        <div className="ag-line ag-brand">
          <button title="返回 FastLLM Hub" onClick={() => go('agents')}>
            <ArrowLeft />
            FastLLM Hub
          </button>
          <button
            className="fh-icon"
            aria-label="收起侧栏"
            onClick={() => {
              collapse(true)
              drawerOpen(false)
            }}
          >
            <PanelLeft />
          </button>
        </div>
        <button className="ag-switch" onClick={() => change('switch')}>
          <Mark id={id} />
          <strong>{names[id]}</strong>
          <ChevronDown />
        </button>
        <div className="ag-links">
          <button onClick={() => open()}>
            <SquarePen />
            {id === 'codex' ? '新建任务' : '新建会话'}
            <kbd aria-hidden="true">Ctrl ⇧ O</kbd>
          </button>
          <button onClick={() => change('search')}>
            <Search />
            搜索会话<kbd aria-hidden="true">Ctrl K</kbd>
          </button>
        </div>
        <div className="ag-side-scroll">
          {visible.some((t) => t.pin) && (
            <>
              <div className="ag-group-label">
                <Pin />
                置顶
              </div>
              {visible.filter((t) => t.pin).map(threadRow)}
            </>
          )}
          <div className="ag-line ag-group-label">
            项目
            <button
              title="添加项目"
              aria-label="添加项目"
              className="fh-icon"
              onClick={() => change('folder')}
            >
              <FolderPlus />
            </button>
          </div>
          {groups.map((g) => {
            const rows = visible.filter((t) => t.project === g && !t.pin)
            if (!g && !rows.length && book.projects.length) return null
            return (
              <div className="ag-group" key={g}>
                <div className="ag-line">
                  <button
                    onClick={() => fold((xs) => (xs.includes(g) ? xs.filter((x) => x !== g) : [...xs, g]))}
                  >
                    {g ? <Folder /> : <MessageSquare />}
                    <span>{g || '未分组'}</span>
                    {closed.includes(g) ? <ChevronRight /> : <ChevronDown />}
                  </button>
                  <button
                    className="fh-icon"
                    title={'在' + (g || '未分组') + '新建会话'}
                    onClick={() => open(undefined, g)}
                  >
                    <Plus />
                  </button>
                </div>
                {!closed.includes(g) &&
                  (rows.length ? rows.map(threadRow) : <div className="ag-quiet">暂无会话</div>)}
              </div>
            )
          })}
        </div>
        <div className="ag-links ag-side-bottom">
          <button onClick={() => change('archive')}>
            <Archive />
            已归档
          </button>
          <button onClick={() => change('versions')}>
            <GitBranch />
            版本管理<small aria-hidden="true">{agent?.current ? 'v' + agent.current : '未安装'}</small>
          </button>
        </div>
      </div>
      <div className="ag-main">
        <div className="ag-line ag-bar">
          <div>
            <button
              className="fh-icon ag-open"
              aria-label="打开侧栏"
              onClick={() => {
                collapse(false)
                drawerOpen(true)
              }}
            >
              <PanelLeft />
            </button>
            <button className="ag-mobile-brand" onClick={() => change('switch')} aria-label="切换 Agent">
              <Mark id={id} />
            </button>
            <button
              className="ag-title"
              onClick={() => (thread ? change('history', thread) : change('project'))}
            >
              <strong>{thread?.title ?? (id === 'codex' ? '新任务' : '新会话')}</strong>
              <ChevronDown />
            </button>
          </div>
          <div>
            {latest && (
              <button
                className="ag-review-btn"
                aria-label="审阅最新补丁"
                onClick={() => {
                  details(false)
                  showReview(latest.job)
                }}
              >
                <FileDiff />
                <Counts patches={changes.get(latest.job)!} />
              </button>
            )}
            <button
              title="近期任务"
              aria-label="近期任务"
              className="fh-icon"
              onClick={() => change('recent')}
            >
              <History />
            </button>
            <button
              className="fh-icon"
              aria-label="会话详情"
              aria-pressed={right}
              title="会话详情"
              onClick={() => {
                showReview('')
                details(!right)
              }}
            >
              <PanelRight />
            </button>
            <button
              title="新建会话"
              aria-label="新建会话"
              className="fh-icon ag-new-top"
              onClick={() => open()}
            >
              <SquarePen />
            </button>
          </div>
        </div>
        {isNew ? (
          <div className="ag-intro">
            <div className="ag-welcome">
              {id !== 'codex' && <Mark id={id} />}
              <h1>
                {id === 'codex'
                  ? '接下来做什么？'
                  : project
                    ? '在 ' + project + ' 中开始'
                    : '今天想做些什么？'}
              </h1>
              <button onClick={() => change(workspaces ? 'access' : id === 'codex' ? 'project' : 'folder')}>
                <FolderPlus />
                {workspaces
                  ? workspace
                    ? '/workspace/' + workspace
                    : '打开工作区'
                  : id === 'codex'
                    ? project || '选择项目'
                    : project
                      ? '打开其他项目'
                      : '打开项目文件夹'}
                <ChevronDown />
              </button>
            </div>
            {composer}
            {id === 'dsh' && (
              <div className="ag-suggestions">
                {harnessExamples.map((x) => (
                  <button
                    key={x.label}
                    onClick={() => {
                      write({ prompt: x.text })
                      field.current?.focus()
                    }}
                  >
                    <x.icon />
                    {x.label}
                  </button>
                ))}
              </div>
            )}
          </div>
        ) : (
          <>
            <div
              className="ag-feed"
              ref={feed}
              onScroll={(e) => {
                const el = e.currentTarget
                pin.current = el.scrollHeight - el.scrollTop - el.clientHeight < 85
                setAway(!pin.current)
              }}
            >
              <div className="ag-steps">
                {thread.steps.map((step, i) => {
                  const processing = running(step)
                  const answer = processing && live?.id === step.job ? live.text : step.text
                  return (
                    <div className="ag-step" key={step.job}>
                      <div className="ag-question">
                        {!!step.files.length && (
                          <div className="ag-files">{step.files.map((f, i) => fileLabel(f, i))}</div>
                        )}
                        <div>{step.prompt}</div>
                      </div>
                      <div className="ag-question-actions">
                        <button
                          className="fh-icon"
                          title="编辑为新消息"
                          aria-label="编辑为新消息"
                          onClick={() => {
                            write({ prompt: step.prompt, files: step.files })
                            field.current?.focus()
                          }}
                        >
                          <Pencil />
                        </button>
                        <CopyButton value={step.prompt} />
                      </div>
                      <div className={'ag-by' + (processing ? ' working' : '')}>
                        <Mark id={id} />
                        <strong>{names[id]}</strong>
                        <small>
                          {processing ? (
                            <>
                              <LoaderCircle className="fh-spin" />
                              {live?.status === 'cancelling'
                                ? '正在停止'
                                : answer
                                  ? '正在生成'
                                  : (live?.phase ?? '正在处理')}{' '}
                              · {Math.max(0, Math.floor((elapsed - thread.at) / 1000))} 秒
                            </>
                          ) : (
                            statuses[step.status] + (step.elapsed ? ' · ' + duration(step) : '')
                          )}
                        </small>
                      </div>
                      {!!(processing ? live?.tools : step.tools)?.length && (
                        <small>{(processing ? live?.tools : step.tools)?.join(' → ')}</small>
                      )}
                      {answer && <Answer text={answer} />}
                      {!processing &&
                        /<(invoke\s+name=|tool_call>)/i.test(answer) &&
                        problem('回复中包含工具调用文本，请以实际工具记录和项目文件为准。')}
                      {!processing && <ModelUsage usage={step.usage} />}
                      {problem(step.error ?? '')}
                      {!processing && (
                        <div className="ag-step-tools">
                          {!!changes.get(step.job)?.length && (
                            <button
                              className="ag-review-btn"
                              onClick={() => {
                                details(false)
                                showReview(step.job)
                              }}
                            >
                              <FileDiff />
                              审阅补丁
                              <Counts patches={changes.get(step.job)!} />
                            </button>
                          )}
                          {answer && <CopyButton value={answer} />}
                          {step.status === 'done' && (
                            <button
                              className="fh-icon"
                              title="从这里创建分支"
                              aria-label="从这里创建分支"
                              onClick={() => fork(thread, i)}
                            >
                              <GitFork />
                            </button>
                          )}
                          {i === thread.steps.length - 1 && (
                            <button
                              className="fh-icon"
                              title="复用这条提问"
                              aria-label="复用这条提问"
                              onClick={() => {
                                write({ prompt: step.prompt, files: step.files })
                                field.current?.focus()
                              }}
                            >
                              <RotateCcw />
                            </button>
                          )}
                          <small>
                            v{step.version} ·{' '}
                            {modelLabel(info.models.find((m) => m.id === step.model)) ?? step.model}
                            {step.tokens ? ' · ' + step.tokens + ' tokens' : ''}
                          </small>
                        </div>
                      )}
                    </div>
                  )
                })}
              </div>
            </div>
            {composer}
          </>
        )}
      </div>
      {patch && <AgentReview patches={patch} close={() => showReview('')} />}
      {right && (
        <div className="ag-info">
          <div className="ag-line">
            <h2>会话详情</h2>
            <button className="fh-icon" aria-label="关闭详情" onClick={() => details(false)}>
              <X />
            </button>
          </div>
          <div className="ag-details">
            <div>
              项目<strong>{project || '未分组'}</strong>
            </div>
            <div>
              Agent<strong>{names[id]}</strong>
            </div>
            <div>
              当前版本
              <button onClick={() => change('versions')}>
                {agent?.current ?? '未安装'}
                <ChevronRight />
              </button>
            </div>
            <div>
              模型
              <button onClick={() => change('model')}>
                {modelLabel(active) ?? '未启动'}
                <ChevronRight />
              </button>
            </div>
            <div>
              引擎<strong>{active?.engine ?? '未启动'}</strong>
            </div>
            <div>
              对话上下文<strong>{nativeThread ? 'Codex 原生线程' : turns.length + ' 轮'}</strong>
            </div>
          </div>
          <div className="ag-line">
            <h2>参考文件</h2>
            <button aria-label="添加文件" className="fh-icon" onClick={() => fileInput.current?.click()}>
              <Plus />
            </button>
          </div>
          {contextFiles.length ? (
            contextFiles.map((f) => (
              <button className="ag-reference" title={f.name} key={f.name} onClick={() => preview(f)}>
                <FileText />
                {shortName(f.name)}
              </button>
            ))
          ) : (
            <p>发送或添加文件后可以在此查看。</p>
          )}
          {thread && (
            <button className="fh-btn" onClick={() => exportThread(thread)}>
              <FileDown />
              导出会话
            </button>
          )}
          {project && (
            <button className="fh-action danger" onClick={() => change('remove')}>
              <Trash2 />
              移除项目分组
            </button>
          )}
          {id === 'codex' ? (
            <p>
              此客户端保存会话与附件。Codex Hub 保存已发送的内容和回复，用于恢复会话。创建分支会另开线程。
            </p>
          ) : (
            <p>会话与所选附件保存在此客户端。发送时会将任务和最近的上下文交给 Hub 处理。</p>
          )}
        </div>
      )}
      {panel === 'versions' && <Versions node={node} only={id} close={() => change()} />}
      {panel === 'switch' && (
        <Modal title="切换 Agent" close={() => change()}>
          {ids.map((k) => (
            <button
              key={k}
              className="ag-option"
              onClick={() => {
                change()
                if (k !== id) location.hash = url(k)
              }}
            >
              <Mark id={k} />
              {names[k]}
              {id === k ? <Check /> : <ChevronRight />}
            </button>
          ))}
          <button className="ag-option" onClick={() => go('agents')}>
            <ArrowLeft />
            返回 Agent 工作台
          </button>
        </Modal>
      )}
      {panel === 'folder' && (
        <Modal title="添加项目" close={() => change()}>
          {workspaces && (
            <button className="ag-option" onClick={() => change('access')}>
              <FolderOpen />
              打开工作区
            </button>
          )}
          <p>
            选择本地文件夹来组织会话。只在本机列出可选文件，发送时仅附上你选择的文本。刷新后引用新文件需重新选择文件夹。
          </p>
          <button className="fh-btn primary" onClick={() => folderInput.current?.click()}>
            <FolderOpen />
            选择文件夹
          </button>
          <form
            className="ag-form"
            onSubmit={(e) => {
              e.preventDefault()
              addProject(query)
            }}
          >
            <input
              autoFocus
              maxLength={70}
              placeholder="或输入分组名称"
              value={query}
              onChange={(e) => search(e.target.value)}
            />
            <button className="fh-btn" disabled={!query.trim()}>
              新建分组
            </button>
          </form>
        </Modal>
      )}
      {panel === 'project' && (
        <Modal title="选择项目" close={() => change()}>
          {workspaces && (
            <button className="ag-option" onClick={() => change('access')}>
              <FolderOpen />
              打开工作区
            </button>
          )}
          {groups.map((g) => (
            <button
              key={g}
              className="ag-option"
              onClick={() => {
                if (thread) {
                  modify(thread.id, { project: g })
                  lastProject.set(id, g)
                } else open(undefined, g)
              }}
            >
              <Folder />
              {g || '未分组'}
              {g === project && <Check />}
            </button>
          ))}
          <button className="ag-option" onClick={() => change('folder')}>
            <FolderPlus />
            添加项目
          </button>
        </Modal>
      )}
      {panel === 'files' && (
        <Modal title="引用项目文件" close={() => change()}>
          <input autoFocus placeholder="查找文件…" value={query} onChange={(e) => search(e.target.value)} />
          {problem(error)}
          <div className="ag-file-list">
            {files
              ?.filter((f) => f.webkitRelativePath.toLowerCase().includes(query.toLowerCase()))
              .slice(0, 80)
              .map((f) => (
                <button className="ag-option" key={f.webkitRelativePath} onClick={() => add([f])}>
                  <FileText />
                  {f.webkitRelativePath}
                  <Plus />
                </button>
              ))}
          </div>
          <small>仅显示不超过 32 KiB 的候选文本文件，最多显示前 80 项。</small>
        </Modal>
      )}
      {panel === 'model' && (
        <Modal title="选择模型" close={() => change()}>
          <RunningModels info={info} close={() => change()} library={() => go('library')}>
            {active && efforts.length > 0 && (
              <label className="ag-line ag-effort">
                思考强度
                <ReasoningSelect
                  agent
                  choices={efforts}
                  value={effort}
                  onChange={(value) => save((b) => ({ ...b, efforts: { ...b.efforts, [active.id]: value } }))}
                />
              </label>
            )}
          </RunningModels>
        </Modal>
      )}
      {panel === 'access' && (
        <Modal title={workspaces ? '选择工作区' : '访问权限'} close={() => change()}>
          {workspaces && (
            <>
              <p>
                项目保存在运行 Hub 的机器上的 /workspace 下，多个 Agent
                共用。选中后可直接读写文件，无法执行终端命令。
                {thread && '切换工作区将新建会话。'}
              </p>
              <form
                className="ag-form"
                onSubmit={(e) => {
                  e.preventDefault()
                  void createWorkspace()
                }}
              >
                <input
                  value={query}
                  maxLength={100}
                  placeholder="新工作区名称"
                  aria-label="新工作区名称"
                  onChange={(e) => search(e.target.value)}
                />
                <button className="fh-btn primary" disabled={!query.trim() || pending}>
                  新建
                </button>
              </form>
              {problem(error)}
              {workspaces.map((name) => (
                <button key={name} className="ag-option" onClick={() => selectWorkspace(name)}>
                  <FolderOpen />
                  {name}
                  {workspace === name && <Check />}
                </button>
              ))}
            </>
          )}
          <button className="ag-option" onClick={() => selectWorkspace('')}>
            <ShieldCheck />
            只读分析
            {!workspace && <Check />}
          </button>
          <p>只读模式只分析消息和附件，不会直接改写项目文件。</p>
        </Modal>
      )}
      {panel === 'recent' && (
        <Modal title="近期任务" close={() => change()}>
          <Recent
            node={node}
            only={id}
            open={(r) => {
              change()
              view(r)
            }}
          />
        </Modal>
      )}
      {job && <JobView job={job} node={node} close={() => view(undefined)} />}
      {file && (
        <Modal title={shortName(file.name) ?? '附件'} close={() => preview(undefined)}>
          <pre className="ag-preview">{file.text}</pre>
        </Modal>
      )}
      {(panel === 'search' || panel === 'archive') && (
        <Modal title={panel === 'search' ? '搜索会话' : '已归档'} close={() => change()}>
          <input
            autoFocus
            aria-label="搜索内容"
            placeholder="搜索标题和消息…"
            value={query}
            onChange={(e) => search(e.target.value)}
          />
          {book.threads
            .filter(
              (t) =>
                (panel !== 'archive' || t.archived) &&
                [t.title, ...t.steps.flatMap((s) => [s.prompt, s.text])].some((s) =>
                  s.toLowerCase().includes(query.trim().toLowerCase()),
                ),
            )
            .map((t) => (
              <button key={t.id} className="ag-option" onClick={() => open(t)}>
                <MessageSquare />
                {t.title}
                {t.archived ? <Archive /> : <ChevronRight />}
              </button>
            ))}
          <small>
            共 {book.threads.filter((t) => panel !== 'archive' || t.archived).length} 个会话 · 本机列表
          </small>
        </Modal>
      )}
      {panel === 'history' && target && (
        <Modal title="会话操作" close={() => change()}>
          <button className="ag-option" onClick={() => modify(target.id, { pin: !target.pin })}>
            <Pin />
            {target.pin ? '取消置顶' : '置顶'}
          </button>
          <button className="ag-option" onClick={() => change('rename', target)}>
            <Pencil />
            重命名
          </button>
          {thread === target && (
            <button className="ag-option" onClick={() => change('project')}>
              <Folder />
              移动到项目
            </button>
          )}
          <button className="ag-option" onClick={() => exportThread(target)}>
            <FileDown />
            导出会话
          </button>
          <button
            className="ag-option"
            disabled={running(target.steps.at(-1))}
            onClick={() => {
              modify(target.id, { archived: !target.archived })
              if (target === thread && !target.archived) open()
            }}
          >
            <Archive />
            {target.archived ? '取消归档' : '归档'}
          </button>
          <button
            className="ag-option danger"
            disabled={running(target.steps.at(-1))}
            onClick={() => change('delete', target)}
          >
            <Trash2 />
            删除会话
          </button>
        </Modal>
      )}
      {panel === 'rename' && target && (
        <Modal title="重命名会话" close={() => change()}>
          <form
            className="ag-form"
            onSubmit={(e) => {
              e.preventDefault()
              modify(target.id, { title: query.trim() })
            }}
          >
            <input
              autoFocus
              maxLength={80}
              aria-label="会话名称"
              value={query}
              onChange={(e) => search(e.target.value)}
            />
            <button className="fh-btn primary" disabled={!query.trim()}>
              保存
            </button>
          </form>
        </Modal>
      )}
      {panel === 'delete' && target && (
        <Modal title="删除会话" close={() => change()}>
          <p>
            将从本机移除「{target.title}」和会话内的附件，无法撤销。
            {id === 'codex' && 'Hub 保存的 Codex 记录会保留。'}
          </p>
          <button
            className="fh-btn danger"
            onClick={() => {
              save((b) => ({ ...b, threads: b.threads.filter((t) => t.id !== target.id) }))
              drafts.delete(keyFor(id, target.id, target.project))
              change()
              if (threadId === target.id) open()
            }}
          >
            <Trash2 />
            确认删除
          </button>
        </Modal>
      )}
      {panel === 'remove' && (
        <Modal title="移除项目分组" close={() => change()}>
          <p>会话将移至未分组。本机文件不会被修改。</p>
          <button className="fh-btn danger" onClick={removeProject}>
            <Trash2 />
            确认移除
          </button>
        </Modal>
      )}
    </div>
  )
}
