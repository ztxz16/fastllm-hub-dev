import { useEffect, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { version as hubVersion } from '../package.json'
import { Studio } from './Studio'
import {
  ArrowUpRight,
  Blocks,
  Bot,
  Box,
  Check,
  ChevronDown,
  Copy,
  Clock3,
  Cpu,
  Download,
  FileText,
  HardDrive,
  History,
  Layers3,
  MousePointer2,
  RefreshCw,
  ShieldCheck,
  SlidersHorizontal,
  Terminal,
  TriangleAlert,
  X,
} from 'lucide-react'
import {
  call,
  pollVisible,
  protocolMismatch,
  type Package,
  type Snapshot,
  type Plan,
  type Job,
  type LogItem,
  type Action,
} from './api'
import './style.css'

type Screen = 'engines' | 'runtimes' | 'extensions' | 'history'
const links = [
  ['engines', '引擎管理', Layers3],
  ['runtimes', '共享运行库', Box],
  ['extensions', '扩展接口', Blocks],
  ['history', '事件记录', History],
] as const
const names: Record<string, string> = {
  fastq4: 'Qwen4 · 35B A3B',
  fastnano: 'NemoChonk Nano · 95B',
  fastdsv41: 'DeepSeek V4.1 Flash',
  fasthy4flash: '腾讯 Hy4.1 Flash',
  fastmuse: 'Muse Glimmer · 30B',
}
const modes = { delta: '差分', full: '完整', reuse: '复用', shared: '共享' }
const statuses = {
  waiting: '等待审批',
  simulated: '已模拟批准',
  rejected: '已拒绝',
  cancelled: '已取消',
  expired: '已过期',
}
const mb = (n: number) =>
  n === 0
    ? '0 B'
    : n < 1024
      ? n + ' B'
      : n < 1048576
        ? (n / 1024).toFixed(1) + ' KiB'
        : (n / 1048576).toFixed(2) + ' MiB'
const sum = (list: number[]) => list.reduce((a, b) => a + b, 0)
const idBase = (p: Package) => p.id.split('-')[0]
const time = (t: number) => new Date(t * 1000).toLocaleTimeString('zh-CN', { hour12: false })
function Brand() {
  return (
    <div className="brand">
      <svg viewBox="0 0 36 36">
        <rect width="36" height="36" rx="10" fill="#123b39" />
        <path d="M5 12l13-7 13 7-13 7z" fill="#83e5c2" />
        <path d="m5 18 3-2 10 5.5L28 16l3 2-13 7z" fill="#53ae98" />
        <path d="m5 24 3-2 10 5.5L28 22l3 2-13 7z" fill="#dbffec" />
      </svg>
      FastLLM Hub
    </div>
  )
}
function EngineIcon({ name }: { name: string }) {
  return (
    <div className={'mark ' + name}>
      <svg
        viewBox="0 0 32 32"
        width="29"
        height="29"
        fill="none"
        stroke="currentColor"
        strokeWidth="2.4"
        strokeLinecap="round"
        strokeLinejoin="round"
      >
        {name === 'fastq4' ? (
          <>
            <path d="m16 3 11 6.5v13L16 29 5 22.5v-13z" />
            <path d="M5 9.5 16 16l11-6.5M16 16v13m-5-16 10 6" />
          </>
        ) : name === 'fasthy4flash' ? (
          <path d="M6 6v20M26 6v20M6 16h7l5-9-2 9h10M16 16l-3 9" />
        ) : name === 'fastmuse' ? (
          <path d="M5 25V7l11 14L27 7v18M14 6h4m-2-2v4" />
        ) : name === 'fastnano' ? (
          <path d="M4 22V10l8 12V10l8 12V10l8 12V10" />
        ) : (
          <>
            <path d="M4 22c8 0 11-14 20-14l4 1-4 5 3 3-7 6H9z" />
            <path d="M12 18 7 8l8 4" />
          </>
        )}
      </svg>
    </div>
  )
}
function Manager({ data, runtimes }: { data: Snapshot; runtimes: boolean }) {
  const [machine, setMachine] = useState(0)
  const [clean, setClean] = useState(false)
  const [selected, setSelected] = useState(['fastq4'])
  const [plan, setPlan] = useState<Plan>()
  const [error, setError] = useState('')
  const [copied, setCopied] = useState(false)
  const device = data.devices[machine]
  const packages = data.catalog.packages
  const engines = packages.filter((p) => p.kind === 'engine' && p.target.sm === device.target.sm)
  const deps = packages.filter(
    (p) => p.kind === 'runtime' && engines.some((e) => e.requires.includes(p.id)),
  )
  useEffect(() => {
    let live = true
    setPlan(undefined)
    setError('')
    setCopied(false)
    if (selected.length)
      call('update.plan', {
        device: clean ? { ...data.devices[machine], installed: {} } : data.devices[machine],
        selected,
      })
        .then((p) => {
          if (live) setPlan(p)
        })
        .catch((e) => {
          if (live) setError(String(e))
        })
    return () => {
      live = false
    }
  }, [machine, selected, clean, data])
  function changeMachine(i: number) {
    const first = packages.find((p) => p.kind === 'engine' && p.target.sm === data.devices[i].target.sm)
    setMachine(i)
    setSelected(first ? [first.id] : [])
  }
  function toggle(id: string) {
    setSelected((prev) => (prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]))
  }
  const items = plan?.transfers ?? []
  const fetched = items.filter((t) => t.download)
  const reused = items.filter((t) => !t.download)
  const full = sum(
    fetched.map(
      (t) => packages.find((p) => p.id === t.component)!.files.find((f) => f.file === t.file)!.full.bytes,
    ),
  )
  const save = full && plan ? 100 * (1 - plan.bytes / full) : 0
  const files = deps.flatMap((p) => p.files)
  const current = (p: Package) =>
    p.files.map((f) => (clean ? undefined : device.installed[p.id + '/' + f.file]))
  const cacheHits = files.filter(
    (f) => !clean && Object.values(device.installed).includes(f.content.sha256),
  )
  async function copy() {
    try {
      await navigator.clipboard.writeText(JSON.stringify(plan, null, 2))
      setCopied(true)
    } catch {
      setError('剪贴板不可用，请使用 CLI 导出计划。')
    }
  }
  return (
    <>
      <div className="title">
        <div>
          <h1>{runtimes ? '共享运行库' : '引擎管理'}</h1>
          <p>
            {runtimes
              ? '按文件摘要复用依赖，各引擎保留独立版本。'
              : '选择要更新的引擎，预览当前设备需要下载的文件。'}
          </p>
        </div>
        <button
          className="plain"
          onClick={() => {
            changeMachine(0)
            setClean(false)
          }}
        >
          <RefreshCw />
          重置示例
        </button>
      </div>
      <div className="toolbar">
        <span className="device">
          <Cpu />
          目标设备
        </span>
        <div className="selector">
          <select aria-label="目标设备" value={machine} onChange={(e) => changeMachine(+e.target.value)}>
            {data.devices.map((d, i) => (
              <option key={i} value={i}>
                {d.target.sm === 120 ? 'RTX PRO 5000' : 'RTX 2080 Ti'} · SM{d.target.sm}
              </option>
            ))}
          </select>
          <ChevronDown />
        </div>
        <span className="sys">
          Linux x64 <em>/</em> 驱动 {device.target.driver}
        </span>
        <button role="switch" aria-checked={clean} className="switch" onClick={() => setClean(!clean)}>
          <i />
          模拟全新安装
        </button>
      </div>
      {runtimes ? (
        <section className="panel">
          <div className="top">
            <h2>
              {deps[0]?.id} <span>v{deps[0]?.version}</span>
            </h2>
            <b className="tag">可供 {engines.length} 个引擎使用</b>
          </div>
          <div className="info">
            运行库清单为测试数据，引用大小按解压后的文件统计。缺失文件会随所选引擎加入下载计划。
          </div>
          {files.map((f) => (
            <div className="file" key={f.file}>
              <HardDrive />
              <div>
                <strong>{f.file}</strong>
                <small>SHA-256　{f.content.sha256.slice(0, 16)}…</small>
              </div>
              <span>{mb(f.content.bytes)}</span>
              <b className={'tag ' + (cacheHits.includes(f) ? 'green' : '')}>
                {cacheHits.includes(f) ? '可复用' : '需下载'}
              </b>
            </div>
          ))}
          <div className="summary">
            本地可复用 {cacheHits.length} / {files.length} 个文件，共{' '}
            {mb(sum(cacheHits.map((f) => f.content.bytes)))}
          </div>
        </section>
      ) : (
        <>
          <div className="workspace">
            <section className="panel engines">
              <div className="top">
                <h2>
                  可用引擎 <span>{engines.length}</span>
                </h2>
                <button
                  className="link"
                  onClick={() =>
                    setSelected(selected.length === engines.length ? [] : engines.map((e) => e.id))
                  }
                >
                  {selected.length === engines.length ? '取消全选' : '全选'}
                </button>
              </div>
              {engines.map((e) => {
                const local = current(e),
                  has = local.some(Boolean),
                  same = local.every((x, i) => x === e.files[i].content.sha256)
                const selectedNow = selected.includes(e.id)
                return (
                  <button
                    key={e.id}
                    className={'engine ' + (selectedNow ? 'active' : '')}
                    aria-pressed={selectedNow}
                    onClick={() => toggle(e.id)}
                  >
                    <span className="check">{selectedNow && <Check size={13} />}</span>
                    <EngineIcon name={idBase(e)} />
                    <div className="name">
                      <strong>
                        {idBase(e)} <small>v{e.version}</small>
                      </strong>
                      <small>{names[idBase(e)]}</small>
                    </div>
                    <b className={'tag ' + (same ? 'green' : has ? 'blue' : '')}>
                      {same ? '已是最新' : has ? '有更新' : '未安装'}
                    </b>
                  </button>
                )
              })}
              <div className="shared">
                <Box />
                共享依赖 <span>{deps[0]?.id}</span>
                <strong>
                  {cacheHits.length}/{files.length} 可复用
                </strong>
              </div>
            </section>
            <section className="panel total">
              <div className="top">
                <h2>预计下载</h2>
                <Download />
              </div>
              <div className="number">
                {mb(plan?.bytes ?? 0).split(' ')[0]} <span>{mb(plan?.bytes ?? 0).split(' ')[1]}</span>
              </div>
              <div className="split">
                <span>
                  {selected.length} 个引擎 · {fetched.length} 个文件
                </span>
                {save > 0 && <b>节省 {save.toFixed(1)}%</b>}
              </div>
              <div className="bars">
                <i style={{ width: (full ? 100 - save : 0) + '%' }} />
              </div>
              <div className="split small">
                <span>变更文件全量包</span>
                <strong>{mb(full)}</strong>
              </div>
              <button className="primary" disabled={!plan} onClick={copy}>
                {copied ? <Check /> : <Copy />}
                {copied ? '已复制 JSON' : '复制更新计划'}
              </button>
            </section>
          </div>
          {error && <p role="alert">{error}</p>}
          <section className="panel details">
            <div className="top">
              <h2>文件清单</h2>
              <small>
                {reused.length} 个复用 · {fetched.length} 个下载
              </small>
            </div>
            {items.length ? (
              <div className="scroll">
                <table>
                  <thead>
                    <tr>
                      <th>文件</th>
                      <th>所属组件</th>
                      <th>方式</th>
                      <th>下载量</th>
                    </tr>
                  </thead>
                  <tbody>
                    {[...fetched, ...reused].map((t) => (
                      <tr key={t.component + t.file}>
                        <td>
                          <FileText />
                          {t.file}
                        </td>
                        <td>{t.component}</td>
                        <td>
                          <b className={'tag ' + (t.mode === 'delta' ? 'blue' : t.download ? '' : 'green')}>
                            {modes[t.mode]}
                          </b>
                        </td>
                        <td>{mb(t.download?.bytes ?? 0)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            ) : (
              <p className="empty">选择一个引擎即可计算更新计划。</p>
            )}
          </section>
        </>
      )}
    </>
  )
}
function Extensions({ history, actions }: { history: boolean; actions: Action[] }) {
  const [jobs, setJobs] = useState<Job[]>([])
  const [events, setEvents] = useState<LogItem[]>([])
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [now, setNow] = useState(Date.now() / 1000)
  function read(signal?: AbortSignal) {
    return Promise.all([call('job.list', null, signal), call('events.list', { after: 0 }, signal)])
  }
  function refresh([j, e]: Awaited<ReturnType<typeof read>>) {
    setJobs(j.reverse())
    setEvents(e.events.reverse())
    setNow(Date.now() / 1000)
    return 4000
  }
  useEffect(() => {
    return pollVisible(read, refresh, (e) => setError(String(e)))
  }, [])
  async function send(a: Action | Job, choice?: boolean) {
    if (busy) return
    setBusy(true)
    setError('')
    try {
      if (typeof a === 'string') await call('job.submit', { key: crypto.randomUUID(), action: a })
      else if (choice === undefined) await call('job.cancel', { job_id: a.job_id })
      else await call('approval.decide', { job_id: a.job_id, approval_id: a.approval_id, allow: choice })
      refresh(await read())
    } catch (e) {
      setError(String(e))
    } finally {
      setBusy(false)
    }
  }
  return (
    <>
      <div className="title">
        <div>
          <h1>{history ? '事件记录' : '扩展接口'}</h1>
          <p>
            {history
              ? '本次服务运行期间的模拟任务按最新事件排序。'
              : '预览一次操作申请，验证授权、拒绝、取消和超时流程。'}
          </p>
        </div>
      </div>
      <div className="notice">
        <ShieldCheck />
        仅演练审批流程。不会读取屏幕、写文件或发送键鼠输入。
      </div>
      {error && <p role="alert">{error}</p>}
      {history ? (
        <section className="panel">
          <div className="top">
            <h2>
              事件流 <span>{events.length}</span>
            </h2>
            <small>协议 v1</small>
          </div>
          {events.length ? (
            events.map((e) => (
              <div className="file" key={e.seq}>
                <Clock3 />
                <div>
                  <strong>
                    #{e.seq}　{jobs.find((j) => j.job_id === e.job_id)?.preview.scope}
                  </strong>
                  <small>
                    {e.job_id.slice(0, 8)} · {time(e.at)}
                  </small>
                </div>
                <b className="tag">{statuses[e.status]}</b>
              </div>
            ))
          ) : (
            <p className="empty">在扩展接口中新建一次审批演练。</p>
          )}
        </section>
      ) : (
        <>
          <div className="providers">
            {!actions.length && <p>服务未提供兼容的演练接口。</p>}
            {actions.map((a) => (
              <section className="panel provider" key={a}>
                <div className="top">
                  <h2>
                    {a === 'agent_draft' ? (
                      <>
                        <Bot /> Agent · 文件提议
                      </>
                    ) : (
                      <>
                        <MousePointer2 /> CUA · 界面操作
                      </>
                    )}
                  </h2>
                  <b className="tag">模拟</b>
                </div>
                <p>{a === 'agent_draft' ? '申请新建一份推理性能摘要。' : '申请在示例画布中点击导出。'}</p>
                <button className="plain" disabled={busy} onClick={() => send(a)}>
                  发起演练 <ArrowUpRight />
                </button>
              </section>
            ))}
          </div>
          <section className="panel">
            <div className="top">
              <h2>
                审批记录 <span>{jobs.length}</span>
              </h2>
              <small>有效期 5 分钟</small>
            </div>
            {jobs.length ? (
              jobs.map((j) => (
                <div className="job" key={j.job_id}>
                  <div className="top">
                    <strong>{j.preview.detail}</strong>
                    <b className={'tag ' + (j.status === 'waiting' ? 'blue' : '')}>{statuses[j.status]}</b>
                  </div>
                  <div className="scope">
                    {j.preview.scope}　·　{j.preview.target}
                  </div>
                  {j.status === 'waiting' && (
                    <div className="decide">
                      <button
                        className="primary"
                        disabled={busy || now >= j.expires}
                        onClick={() => send(j, true)}
                      >
                        <Check />
                        模拟允许一次
                      </button>
                      <button className="plain" disabled={busy} onClick={() => send(j, false)}>
                        <X />
                        拒绝
                      </button>
                      <button className="link" disabled={busy} onClick={() => send(j)}>
                        取消任务
                      </button>
                      <small>{time(j.expires)} 到期</small>
                    </div>
                  )}
                </div>
              ))
            ) : (
              <p className="empty">选择上方任意接口开始演练。</p>
            )}
          </section>
        </>
      )}
    </>
  )
}
function App() {
  const [screen, setScreen] = useState<Screen>('engines')
  const [data, setData] = useState<Snapshot>()
  const [actions, setActions] = useState<Action[]>([])
  const [error, setError] = useState('')
  async function connect() {
    setError('')
    try {
      const hello = await call('hello', null)
      if (hello.live_execution !== false || !['fixture', 'studio'].includes(hello.mode))
        throw Error('接口版本不匹配')
      const known = { agent: 'agent_draft', cua: 'cua_click' } as const
      setActions(
        Object.entries(known)
          .filter(([id, action]) =>
            hello.providers.some(
              (p) => p.id === id && p.action === action && p.api === 1 && p.simulation === true,
            ),
          )
          .map(([, action]) => action),
      )
      setData(await call('catalog.inspect', null))
    } catch (e) {
      setError(String(e))
    }
  }
  useEffect(() => {
    void connect()
  }, [])
  return (
    <div className="shell">
      <aside>
        <Brand />
        <button
          onClick={() => {
            location.hash = ''
            location.reload()
          }}
        >
          ← 返回工作台
        </button>
        <div className="divider">资源管理</div>
        {links.map(([key, title, Icon], i) => (
          <div key={key}>
            {i === 2 && <div className="divider">开发与调试</div>}
            <button
              className={screen === key ? 'current' : ''}
              aria-current={screen === key ? 'page' : undefined}
              onClick={() => setScreen(key)}
            >
              <Icon />
              {title}
            </button>
          </div>
        ))}
        <div className="spacer" />
        <div className="stamp">
          <Terminal /> FastLLM Hub <span>{hubVersion}</span>
        </div>
      </aside>
      <div className="main">
        <header>
          <div>
            <SlidersHorizontal />
            控制台 <em>/</em> <b>{links.find((l) => l[0] === screen)?.[1]}</b>
          </div>
          <div>
            <span className="light" />
            {data ? '本地演练' : '连接中'}
            <em>·</em> API v1
          </div>
        </header>
        <main>
          {error ? (
            <section className="panel">
              <h2>
                <TriangleAlert /> 无法连接本地服务
              </h2>
              <p>请启动 fastllm-hub serve 后重试。</p>
              <p>{error}</p>
              <button className="plain" onClick={connect}>
                重试连接
              </button>
            </section>
          ) : data ? (
            <>
              {screen === 'engines' || screen === 'runtimes' ? (
                <Manager data={data} runtimes={screen === 'runtimes'} />
              ) : (
                <Extensions history={screen === 'history'} actions={actions} />
              )}
              <footer>
                <ShieldCheck />
                离线测试数据 · 设备、制品与版本均为示例。本页不会安装软件或修改引擎。
              </footer>
            </>
          ) : (
            <p>正在读取本地目录…</p>
          )}
        </main>
      </div>
    </div>
  )
}
function Root() {
  const [blocked, setBlocked] = useState(protocolMismatch.aborted)
  useEffect(() => {
    const show = () => setBlocked(true)
    if (protocolMismatch.aborted) show()
    protocolMismatch.addEventListener('abort', show)
    return () => protocolMismatch.removeEventListener('abort', show)
  }, [])
  return (
    <>
      {blocked && (
        <div className="protocol-notice" role="alert">
          <span>{protocolMismatch.reason.message} 已暂停自动请求，请先保存草稿。</span>
          <button onClick={() => location.reload()}>刷新页面</button>
        </div>
      )}
      {location.hash === '#lab' ? <App /> : <Studio blocked={blocked} />}
    </>
  )
}

createRoot(document.getElementById('root')!).render(<Root />)
