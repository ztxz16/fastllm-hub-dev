import { useEffect, useState } from 'react'
import { ArrowUp, CheckCheck, Download, HardDrive, Pause, Play, RotateCcw } from 'lucide-react'
import {
  call,
  pollVisible,
  type LocalModel,
  type StudioState,
  type InstallOptions,
  type SetupOptions,
  type Advice,
} from './api'
import './downloads.css'

export type FileCommand =
  | 'model.download'
  | 'model.install'
  | 'model.repair'
  | 'model.verify'
  | 'model.pause'
  | 'model.resume'
  | 'model.prioritize'
  | 'model.cancel'
type Control = (op: FileCommand, m: LocalModel) => void
export const fmt = (n: number) =>
  n >= 2 ** 30
    ? (n / 2 ** 30).toFixed(2) + ' GiB'
    : n >= 2 ** 20
      ? (n / 2 ** 20).toFixed(1) + ' MiB'
      : n > 0
        ? Math.ceil(n / 1024) + ' KiB'
        : '0 B'
const label = { download: '下载', verify: '校验', repair: '修复' }
const states = {
  queued: '排队中',
  downloading: '下载中',
  verifying: '校验中',
  pausing: '暂停中',
  paused: '已暂停',
  failed: '失败',
  done: '已完成',
}
export const activeDownload = (m: LocalModel) =>
  ['downloading', 'verifying', 'pausing', 'queued'].includes(m.status)
export const hasTask = (m: LocalModel) =>
  !!m.task || activeDownload(m) || m.status === 'paused' || m.status === 'failed'
export function insufficientSpace(info: StudioState, m: LocalModel) {
  if (m.status === 'installed' || activeDownload(m)) return false
  if (!info.locations?.length) return info.free_bytes != null && diskLeft(m, m.storage) > info.free_bytes
  return info.locations.every(
    (l) =>
      (m.fixed && l.id !== m.storage) ||
      !l.online ||
      (l.free_bytes != null && diskLeft(m, l.id) > l.free_bytes - l.reserved),
  )
}
const taskState = (m: LocalModel) =>
  m.task?.status ?? (activeDownload(m) ? (m.status as keyof typeof states) : 'paused')
const rank = (m: LocalModel) =>
  m.task?.position ?? (activeDownload(m) ? 0 : m.task?.status === 'done' ? 1000 : 500)
const remaining = (m: LocalModel) => Math.max(0, m.size - m.bytes)
export const left = (m: LocalModel) => Math.max(0, remaining(m) - (m.reuse?.bytes ?? 0))
const diskLeft = (m: LocalModel, id?: string) => Math.max(0, remaining(m) - (m.reuse?.links[id ?? ''] ?? 0))
function eta(seconds: number) {
  const minutes = Math.ceil(seconds / 60)
  if (seconds < 60) return '不到 1 分钟'
  return minutes < 60 ? minutes + ' 分钟' : Math.floor(minutes / 60) + ' 小时 ' + (minutes % 60) + ' 分钟'
}

export function TransferProgress({ m }: { m: LocalModel }) {
  const task = m.task
  const s = taskState(m)
  const verify = s === 'verifying' || task?.action === 'verify' || task?.action === 'repair'
  const done = verify ? (task?.checked ?? 0) : m.bytes
  const fraction = m.size ? Math.min(100, (100 * done) / m.size) : 0
  const speed = s === 'downloading' && !!m.speed && task?.action !== 'repair'
  return (
    <div className="fh-progress dl-progress">
      <div
        role="progressbar"
        aria-label={verify ? 'SHA-256 校验' : '下载进度'}
        aria-valuenow={Math.floor(fraction)}
      >
        <i style={{ width: fraction + '%' }} />
      </div>
      <small>
        {s === 'queued' ? '等待第 ' + task?.position + ' 位' : states[s]} · {verify ? 'SHA-256 · ' : ''}
        {fmt(done)} / {fmt(m.size)} · {fraction.toFixed(1)}%
        {speed && (
          <>
            {' '}
            · {fmt(m.speed!)}/s {left(m) > 0 && ' · 传输还需约 ' + eta(left(m) / m.speed!)}
          </>
        )}
      </small>
      {task && activeDownload(m) && s !== 'queued' && (
        <small>
          已校验 {task.files} / {m.file_count} 个文件{task.current && ' · ' + task.current}
        </small>
      )}
    </div>
  )
}

export function InstallPlan({
  model,
  includeDraft,
  shared,
  info,
  repair,
  disabled,
  close,
  confirm,
  runtime,
  advice,
  start,
  nodes,
}: {
  model: LocalModel
  includeDraft?: boolean
  shared?: SetupOptions['shared']
  info: StudioState
  repair: boolean
  disabled: boolean
  close: () => void
  confirm?: (op: FileCommand, m: LocalModel, options?: InstallOptions) => void
  runtime: () => void
  advice?: Advice
  nodes: () => void
  start: (m: LocalModel, ticket: string, options: SetupOptions) => void
}) {
  const installed = model.status === 'installed' && !repair
  const draft = info.drafts?.find((x) => x.id === model.draft_id)
  const dest = installed && includeDraft && draft ? draft : model
  const [storage, choose] = useState(() => {
    const space = info.locations?.filter(
      (l) => l.online && (l.free_bytes == null || l.free_bytes - l.reserved >= diskLeft(dest, l.id)),
    )
    return !dest.fixed && space?.length && !space.some((l) => l.id === dest.storage)
      ? space[0].id
      : dest.storage
  })
  const guided =
    info.guided &&
    !model.draft &&
    !repair &&
    info.engine.status === 'idle' &&
    (!info.setup || info.setup.stage === 'failed')
  const [withDraft, toggle] = useState(!!includeDraft)
  const [check, set] = useState<{ warning?: string | null }>()
  useEffect(() => {
    if (repair || guided) return
    return pollVisible(
      (signal) => call('model.preflight', { id: model.id }, signal),
      (v) => {
        if (v.checking) return 350
        set(v)
      },
      (e) => {
        set({ warning: '当前无法检查引擎，仍可仅下载权重。' + String(e) })
        return false
      },
    )
  }, [model.id, repair, guided])
  const m = [...info.models, ...(info.drafts ?? [])].find(
    (x) => x.id === model.id && x.revision === model.revision,
  )
  if (
    !m ||
    (m.local && !installed) ||
    activeDownload(m) ||
    (!repair && (m.status === 'installed') !== installed)
  )
    return <p>模型状态已变更，请关闭后重新选择。</p>
  const optional =
    (!installed || shared) &&
    draft &&
    !draft.local &&
    ['available', 'paused', 'failed'].includes(draft.status)
  const bundle = optional && withDraft ? draft : undefined
  const location = info.locations?.find((l) => l.id === (dest.fixed ? dest.storage : storage))
  const other = bundle?.fixed ? info.locations?.find((l) => l.id === bundle.storage) : location
  const reserved = location?.reserved ?? info.downloads?.reserved ?? 0
  const free = location ? location.free_bytes : info.free_bytes
  const extra = bundle ? left(bundle) : 0
  const extraDisk = bundle ? diskLeft(bundle, other?.id) : 0
  const mainDisk = installed ? 0 : diskLeft(m, location?.id)
  const transfer = !installed || !!bundle
  const split = other?.volume !== location?.volume
  const short =
    !repair &&
    transfer &&
    ((free != null && mainDisk + (split ? 0 : extraDisk) > free - reserved) ||
      (split && other?.free_bytes != null && extraDisk > other.free_bytes - other.reserved))
  const offline =
    transfer && (location?.online === false || other?.online === false || (!!storage && !location))
  const fit = guided ? advice?.models?.[m.id] : undefined
  const pkg = fit?.level === 'blocked' ? undefined : fit?.package
  const warning = guided ? advice?.error || (fit?.level === 'blocked' ? fit.reason : '') : check?.warning
  const waiting = [...info.models, ...(info.drafts ?? [])].some(activeDownload)
  const canSetup = guided && advice?.ticket && fit && fit.level !== 'blocked' && (m.supported || !!pkg)
  const options = { storage: transfer ? location?.id : undefined, draft_revision: bundle?.revision }
  return (
    <div className="dl-plan">
      <div>
        <h3>{m.name}</h3>
        <small>{m.local ? '只读导入 · 保留原目录' : m.repo + ' · ' + m.revision?.slice(0, 8)}</small>
      </div>
      <dl>
        <dt>推理节点</dt>
        <dd>
          {info.os} · {m.engine}{' '}
          {m.supported ? '已安装' : pkg ? 'v' + pkg.version + ' · SM' + pkg.sm : '待安装'}
        </dd>
        {pkg && (
          <>
            <dt>引擎及依赖</dt>
            <dd>
              {fmt(pkg.bytes)}
              {pkg.runtime.length ? ' · ' + pkg.runtime.join('、') : ''}
            </dd>
            {pkg.libraries.length > 0 && (
              <>
                <dt>系统需提供</dt>
                <dd>{pkg.libraries.join('、')}</dd>
              </>
            )}
          </>
        )}
        <dt>{installed ? (bundle ? '草稿目录' : '本地权重') : '节点目录'}</dt>
        <dd>
          {!transfer ? (
            m.file
          ) : !repair && !dest.fixed && (info.locations?.length ?? 0) > 1 ? (
            <select value={storage} aria-label="下载位置" onChange={(e) => choose(e.target.value)}>
              {info.locations?.map((l) => (
                <option key={l.id} disabled={!l.online} value={l.id}>
                  {l.path}
                  {l.default ? ' · 默认' : ''}
                </option>
              ))}
            </select>
          ) : (
            (location?.path ?? info.directory)
          )}
        </dd>
        <dt>完整权重</dt>
        <dd>
          {fmt(m.size)} · {m.file_count} 个文件
        </dd>
        {!repair && !installed && (
          <>
            <dt>已接收 · 待复核</dt>
            <dd>{fmt(m.bytes)}</dd>
          </>
        )}
        {transfer && !repair && (m.reuse || bundle?.reuse) && (
          <>
            <dt>预计本地复用</dt>
            <dd>
              {(m.reuse?.files ?? 0) + (bundle?.reuse?.files ?? 0)} 个文件 ·{' '}
              {fmt((m.reuse?.bytes ?? 0) + (bundle?.reuse?.bytes ?? 0))}
            </dd>
            <dt>预计新增占用</dt>
            <dd>{fmt(mainDisk + extraDisk)} · 同盘优先共享，跨盘复制</dd>
          </>
        )}
        {transfer && free != null && (
          <>
            <dt>磁盘可用</dt>
            <dd>{fmt(free)}</dd>
          </>
        )}
        {transfer && reserved > 0 && (
          <>
            <dt>其他任务预留</dt>
            <dd>{fmt(reserved)}</dd>
          </>
        )}
        {draft && !repair && (shared ? shared.options.speculative === 'dflash2' : !installed) && (
          <>
            <dt>推测解码</dt>
            <dd>
              {shared && bundle ? (
                'DFlash2 · 需补齐 ' + fmt(extra)
              ) : optional ? (
                <label className="dl-draft">
                  <input type="checkbox" checked={withDraft} onChange={(e) => toggle(e.target.checked)} />
                  同时下载 DFlash2 · {fmt(left(draft))}
                </label>
              ) : draft.status === 'installed' ? (
                'DFlash2 已就绪，可复用'
              ) : activeDownload(draft) ? (
                'DFlash2 已在队列'
              ) : (
                '草稿不可用，请检查文件'
              )}
            </dd>
            {bundle && (
              <>
                <dt>草稿来源</dt>
                <dd>
                  {bundle.repo} · {bundle.revision?.slice(0, 8)}
                  {other?.id !== location?.id && <small> · {other?.path}</small>}
                </dd>
              </>
            )}
          </>
        )}
        {transfer && (
          <>
            <dt>{repair ? '修复范围' : pkg ? '安装总下载量' : '权重剩余下载量'}</dt>
            <dd>
              <b>{repair ? '仅缺失或损坏的文件' : fmt(left(m) + extra + (pkg?.bytes ?? 0))}</b>
            </dd>
          </>
        )}
      </dl>
      {repair ? (
        <p>逐文件校验，发现损坏时从 ModelScope 补齐。修复完成前无法启动，可能需要额外的单个分片空间。</p>
      ) : (
        <>
          {!shared && (
            <p className={warning || fit?.level === 'review' ? 'dl-warn' : ''}>
              {warning ||
                (fit
                  ? fit.reason +
                    (fit.host_mib ? ' · 建议可用主存约 ' + (fit.host_mib / 1024).toFixed(1) + ' GiB' : '')
                  : (guided ? !advice : !check)
                    ? '正在检查节点引擎与显卡…'
                    : '节点环境初筛通过，启动时会重新规划显存与并发。')}
            </p>
          )}
          {canSetup ? (
            <small>
              {pkg ? '先安装已签名清单中的引擎和运行库。' : ''}
              {installed ? '直接复用已有主模型。' : '优先校验本地文件，缺失或损坏时从 ModelScope 下载。'}
              {shared ? '仅在本机方案与分享参数一致时启动。' : '节点将自动规划并启动，无合适方案时保留文件。'}
              {bundle ? '将启用 DFlash2。' : ''}
            </small>
          ) : (
            <small>
              {installed
                ? '可在运行管理检查更新，或连接有兼容引擎的节点。'
                : '仅从 ModelScope 下载权重，不会自动切换模型。'}
            </small>
          )}
          {pkg && waiting && <small>请先暂停其他下载，再安装引擎。</small>}
          {installed && !guided && <small>请先结束当前模型或准备任务，再安装另一个引擎。</small>}
        </>
      )}
      {offline && <p className="fh-error">目录不可用，请检查存储位置。</p>}
      {short && <p className="fh-error">扣除队列预留后空间不足，请释放磁盘空间或暂停其他任务。</p>}
      <div className="fh-controls">
        <button className="fh-btn" onClick={close}>
          取消
        </button>
        {warning && (
          <button className="fh-btn" onClick={nodes}>
            连接节点
          </button>
        )}
        {!m.supported && (warning || installed) && (
          <button className="fh-btn" onClick={runtime}>
            运行管理
          </button>
        )}
        {!installed && confirm && (
          <button
            className={guided || warning ? 'fh-btn' : 'fh-btn primary'}
            disabled={disabled || short || offline || (!repair && !guided && !check)}
            onClick={() =>
              confirm(repair ? 'model.repair' : info.downloads ? 'model.install' : 'model.download', m, {
                storage: location?.id,
                draft_revision: bundle?.revision,
              })
            }
          >
            <Download />
            {repair
              ? '确认修复'
              : warning || canSetup || guided
                ? '仅下载权重'
                : waiting
                  ? '加入队列'
                  : m.bytes
                    ? '继续下载'
                    : '开始下载'}
          </button>
        )}
        {canSetup && (
          <button
            className="fh-btn primary"
            disabled={disabled || short || offline || (!!pkg && waiting)}
            onClick={() => start(m, advice!.ticket!, { ...options, shared })}
          >
            <Play />
            {shared
              ? transfer || pkg
                ? '补齐并按分享配置运行'
                : '按分享配置运行'
              : installed
                ? pkg
                  ? '安装引擎并启动'
                  : '自动启动'
                : '安装并开始对话'}
          </button>
        )}
      </div>
    </div>
  )
}

export function Downloads({
  items,
  info,
  disabled,
  control,
  plan,
  remove,
  launch,
}: {
  items: LocalModel[]
  info: StudioState
  disabled: boolean
  control: Control
  plan: (m: LocalModel, repair?: boolean) => void
  remove: (m: LocalModel) => void
  launch: (m: LocalModel) => void
}) {
  const count = items.filter(activeDownload).length
  return (
    <div className="dl-list">
      <div className="dl-storage">
        <HardDrive />
        <div>
          <b>
            {info.os} 节点 ·{' '}
            {(info.locations?.length ?? 0) > 1 ? info.locations?.length + ' 个存储位置' : info.directory}
          </b>
          <small>
            {count} 个任务进行中或排队 · 预计还需写入 {fmt(info.downloads?.reserved ?? 0)}
            {(info.locations?.length ?? 0) < 2 &&
              info.free_bytes != null &&
              ' · 磁盘可用 ' + fmt(info.free_bytes)}
          </small>
        </div>
      </div>
      {[...items]
        .sort((a, b) => rank(a) - rank(b))
        .map((m) => {
          const s = taskState(m)
          const op = m.task?.action ?? 'download'
          const busy = disabled || info.engine.id === m.id || (!!m.in_use && op !== 'download')
          return (
            <section key={m.id} className="fh-card">
              <div className="fh-row">
                <div>
                  <h2>{m.name}</h2>
                  <small>
                    {m.engine} · {label[op]} · {m.revision?.slice(0, 8)}
                  </small>
                </div>
                <span className={'dl-status ' + s}>
                  {s === 'done' && <CheckCheck />}
                  {states[s]}
                </span>
              </div>
              {(info.locations?.length ?? 0) > 1 && (
                <small>{info.locations?.find((l) => l.id === m.storage)?.path}</small>
              )}
              {s !== 'done' && <TransferProgress m={m} />}
              {m.error && <div className="fh-error">{m.error}</div>}
              <div className="fh-controls">
                {s === 'queued' && (m.task?.position ?? 0) > 1 && (
                  <button className="fh-btn" disabled={busy} onClick={() => control('model.prioritize', m)}>
                    <ArrowUp />
                    下一个下载
                  </button>
                )}
                {activeDownload(m) && (
                  <button
                    className="fh-btn"
                    disabled={busy || s === 'pausing'}
                    onClick={() => control('model.pause', m)}
                  >
                    <Pause />
                    暂停
                  </button>
                )}
                {(s === 'paused' || s === 'failed') && (
                  <>
                    {op === 'download' && m.bytes > 0 && (
                      <button className="fh-btn" disabled={busy} onClick={() => remove(m)}>
                        清理未完成文件
                      </button>
                    )}
                    {op === 'verify' && m.managed && s === 'failed' && (
                      <button className="fh-btn" disabled={busy} onClick={() => plan(m, true)}>
                        修复
                      </button>
                    )}
                    <button
                      className="fh-btn primary"
                      disabled={busy}
                      onClick={() => (op === 'download' ? plan(m) : control('model.resume', m))}
                    >
                      <RotateCcw />
                      {s === 'failed' ? '重试' : '继续'}
                      {label[op]}
                    </button>
                  </>
                )}
                {m.task && ['queued', 'paused', 'failed', 'done'].includes(s) && (
                  <button className="fh-btn" disabled={busy} onClick={() => control('model.cancel', m)}>
                    {s === 'done' ? '清除记录' : '取消任务，保留文件'}
                  </button>
                )}
                {s === 'done' &&
                  !m.draft &&
                  m.status === 'installed' &&
                  !info.engine.id &&
                  info.engine.status === 'idle' && (
                    <button className="fh-btn primary" disabled={busy} onClick={() => launch(m)}>
                      <Play />
                      {m.supported ? '启动配置' : '安装引擎'}
                    </button>
                  )}
              </div>
            </section>
          )
        })}
    </div>
  )
}
