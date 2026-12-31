import { useState } from 'react'
import {
  ArrowUp,
  Check,
  ChevronDown,
  Download,
  HardDrive,
  Pause,
  Play,
  RotateCcw,
  Settings2,
  Trash2,
  Wrench,
  X,
} from 'lucide-react'
import type { LocalModel, StudioState, InstallOptions, SetupOptions, Advice } from './api'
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
function libraryFor(info: StudioState, model: LocalModel) {
  return info.locations?.find((l) => (model.fixed && model.storage ? l.id === model.storage : l.default))
}
export function insufficientSpace(info: StudioState, m: LocalModel) {
  if (m.status === 'installed' || activeDownload(m)) return false
  const folder = libraryFor(info, m)
  if (!folder) return !!info.locations?.length || (info.free_bytes != null && diskLeft(m) > info.free_bytes)
  return (
    !folder.online ||
    (folder.free_bytes != null && diskLeft(m, folder.id) > folder.free_bytes - folder.reserved)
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
  const hours = Math.floor(minutes / 60)
  const rest = minutes % 60
  return '约 ' + [hours && hours + ' 小时', rest && rest + ' 分钟'].filter(Boolean).join(' ')
}

export function TransferProgress({ m, compact = false }: { m: LocalModel; compact?: boolean }) {
  const task = m.task
  const s = taskState(m)
  const transfer = task?.action === 'download' && (s === 'downloading' || s === 'verifying')
  const verify = !transfer && (s === 'verifying' || task?.action === 'verify' || task?.action === 'repair')
  const done = verify ? (task?.checked ?? 0) : m.bytes
  const fraction = m.size ? (done >= m.size ? 100 : Math.min(99.9, (100 * done) / m.size)) : 0
  const speed = s === 'downloading' && task?.action !== 'repair' ? m.speed : 0
  const remaining = left(m)
  const time = speed && speed > 0 && remaining > 0 ? ' · 传输还需' + eta(remaining / speed) : ''
  const status = s === 'queued' ? '等待第 ' + task?.position + ' 位' : states[s]
  const summary = transfer ? '已下载' : status
  const checked = task ? '已校验 ' + task.files + '/' + m.file_count + ' 个文件' : ''
  const progress = transfer ? ' · ' + checked : ''
  if (compact) return <>{summary} · {fraction.toFixed(1)}%{progress}{time}</>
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
        {summary} · {verify ? 'SHA-256 · ' : ''}
        {fmt(done)} / {fmt(m.size)} · {fraction.toFixed(1)}%
        {!!speed && ' · ' + fmt(speed) + '/s' + time}
      </small>
      {task && activeDownload(m) && s !== 'queued' && (
        <small>
          {checked}{task.current && ' · ' + task.current}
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
  start: (m: LocalModel, ticket: string, options: SetupOptions) => void
}) {
  const installed = model.status === 'installed' && !repair
  const draft = info.drafts?.find((x) => x.id === model.draft_id)
  const draftName = model.engine === 'fastdsv41' ? 'DSpark' : 'DFlash2'
  const media = !!model.category && model.category !== 'text'
  // Only an explicit engine install or shared launch can start a setup job.
  const setup = (installed || !!shared) && !media && !model.download_only && !model.draft && !repair
  const guided =
    setup &&
    info.guided &&
    info.engine.status === 'idle' &&
    (!info.setup || info.setup.stage === 'failed')
  const [withDraft, toggle] = useState(!!includeDraft)
  const inventory = [...info.models, ...(info.assets ?? []), ...(info.drafts ?? [])]
  const m = inventory.find((x) => x.id === model.id && x.revision === model.revision)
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
  const location = libraryFor(info, installed && bundle ? bundle : m)
  const other = bundle ? libraryFor(info, bundle) : location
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
    transfer &&
    (location?.online === false ||
      other?.online === false ||
      (!!info.locations?.length && (!location || !other)))
  const fit = guided ? advice?.models?.[m.id] : undefined
  const pkg = fit?.level === 'blocked' ? undefined : fit?.package
  const warning = guided && (advice?.error || (fit?.level === 'blocked' ? fit.reason : ''))
  const waiting = inventory.some(activeDownload)
  const canSetup = guided && advice?.ticket && fit && fit.level !== 'blocked' && (m.supported || !!pkg)
  const options = { storage: transfer ? location?.id : undefined, draft_revision: bundle?.revision }
  const total = (installed ? 0 : left(m)) + extra + (pkg?.bytes ?? 0)
  const details = (
    <>
      <div>
        {!shared && <h3>{m.name}</h3>}
        <small>{m.local ? '只读导入 · 保留原目录' : m.repo + ' · ' + m.revision?.slice(0, 8)}</small>
      </div>
      <dl>
        {setup && (
          <>
            <dt>运行环境</dt>
            <dd>
              {info.os} · {m.supported ? '已安装' : pkg ? 'v' + pkg.version + ' · SM' + pkg.sm : '待安装'}
            </dd>
          </>
        )}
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
        <dt>{transfer ? (location?.default === false ? '原下载目录' : '模型库文件夹') : '本地权重'}</dt>
        <dd>{transfer ? (location?.path ?? info.directory) : m.file}</dd>
        <dt>完整权重</dt>
        <dd>
          {fmt(m.size)}{m.file_count != null && ' · ' + m.file_count + ' 个文件'}
        </dd>
        {!repair && !installed && (!shared || m.bytes > 0) && (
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
        {draft &&
          !repair &&
          (shared ? shared.options.speculative === draftName.toLowerCase() : !installed) && (
            <>
              <dt>推测解码</dt>
              <dd>
                {shared && bundle ? (
                  draftName + ' · 需补齐 ' + fmt(extra)
                ) : optional ? (
                  <label className="dl-draft">
                    <input type="checkbox" checked={withDraft} onChange={(e) => toggle(e.target.checked)} />
                    同时下载 {draftName} · {fmt(left(draft))}
                  </label>
                ) : draft.status === 'installed' ? (
                  draftName + ' 已就绪，可复用'
                ) : activeDownload(draft) ? (
                  draftName + ' 已在队列'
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
        {transfer && !shared && (
          <>
            <dt>{repair ? '修复范围' : pkg ? '安装总下载量' : '权重剩余下载量'}</dt>
            <dd>
              <b>{repair ? '仅缺失或损坏的文件' : fmt(total)}</b>
            </dd>
          </>
        )}
      </dl>
    </>
  )
  return (
    <div className="dl-plan">
      {shared ? (
        <details className="si-fold">
          <summary>
            {transfer || pkg ? <Download /> : <HardDrive />}
            {transfer || pkg ? '下载明细' : '本地文件'}
            <span>{transfer || pkg ? '预计下载 ' + fmt(total) : '已就绪'}</span>
            <ChevronDown />
          </summary>
          {details}
        </details>
      ) : (
        details
      )}
      {repair ? (
        <p>逐文件校验，发现损坏时从 ModelScope 补齐。修复完成前无法启动，可能需要额外的单个分片空间。</p>
      ) : !setup ? (
        <p>
          {m.download_only
            ? '仅下载权重，当前版本的 Hub 不支持直接启动此格式。'
            : m.draft
              ? '配套模块，随对应的主模型使用。'
              : '下载完成后，可在「新增启动项」中选择此模型。'}
        </p>
      ) : (
        <>
          {!shared && guided && (
            <p className={warning || fit?.level === 'review' ? 'dl-warn' : ''}>
              {warning ||
                (fit
                  ? fit.reason +
                    (fit.host_mib ? ' · 建议可用主存约 ' + (fit.host_mib / 1024).toFixed(1) + ' GiB' : '')
                  : '正在检查引擎与显卡…')}
            </p>
          )}
          {canSetup && shared ? (
            (transfer || pkg) && (
              <small>
                {pkg && '先安装引擎及依赖。'}
                {transfer && '从 ModelScope 下载缺少的文件，'}参数与分享配置一致时才会启动。
              </small>
            )
          ) : canSetup ? (
            <small>
              {pkg ? '先安装匹配的引擎和运行库。' : ''}
              {installed ? '直接复用已有主模型。' : '优先校验本地文件，缺失或损坏时从 ModelScope 下载。'}
              Hub 将自动规划并启动，无合适方案时保留文件。
              {bundle ? '将启用 ' + draftName + '。' : ''}
            </small>
          ) : installed && guided && (warning || fit) ? (
            <small>请在「运行管理」中检查并安装兼容引擎。</small>
          ) : null}
          {pkg && waiting && <small>请先暂停其他下载，再安装引擎。</small>}
          {installed && !guided && <small>请先结束当前模型或准备任务，再安装另一个引擎。</small>}
        </>
      )}
      {offline && <p className="fh-error">文件夹不可用，请检查模型库路径或磁盘挂载。</p>}
      {short && <p className="fh-error">扣除队列预留后空间不足，请释放磁盘空间或暂停其他任务。</p>}
      <div className="fh-controls">
        <button className="fh-btn" onClick={close}>
          取消
        </button>
        {setup && !m.supported && (warning || installed) && (
          <button className="fh-btn" onClick={runtime}>
            运行管理
          </button>
        )}
        {!installed && confirm && (
          <button
            className="fh-btn primary"
            disabled={disabled || short || offline}
            onClick={() =>
              confirm(repair ? 'model.repair' : info.downloads ? 'model.install' : 'model.download', m, {
                storage: location?.id,
                draft_revision: bundle?.revision,
              })
            }
          >
            <Download />
            {repair ? '确认修复' : waiting ? '加入队列' : m.bytes ? '继续下载' : '开始下载'}
          </button>
        )}
        {canSetup && (
          <button
            className="fh-btn primary"
            disabled={disabled || short || offline || (!!pkg && waiting)}
            onClick={() => start(m, advice!.ticket!, { ...options, shared })}
          >
            {shared && (transfer || pkg) ? <Download /> : <Play />}
            {shared
              ? transfer || pkg
                ? '下载并按分享配置运行'
                : '按分享配置运行'
              : pkg
                ? '安装引擎并启动'
                : '自动启动'}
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
  configure,
}: {
  items: LocalModel[]
  info: StudioState
  disabled: boolean
  control: Control
  plan: (m: LocalModel, repair?: boolean) => void
  remove: (m: LocalModel) => void
  launch: (m: LocalModel) => void
  configure: (m: LocalModel) => void
}) {
  return (
    <div className="dl-list">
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
                    {label[op]} · {fmt(m.size)}
                  </small>
                </div>
                {(s === 'done' || s === 'failed') && (
                  <span className={'dl-status ' + s}>
                    {s === 'done' && <Check />}
                    {states[s]}
                  </span>
                )}
              </div>
              {libraryFor(info, m)?.default === false && (
                <small>原下载目录 · {libraryFor(info, m)?.path}</small>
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
                      <button className="fh-btn danger" disabled={busy} onClick={() => remove(m)}>
                        <Trash2 />
                        清理未完成文件
                      </button>
                    )}
                    {op === 'verify' && m.managed && s === 'failed' && (
                      <button className="fh-btn" disabled={busy} onClick={() => plan(m, true)}>
                        <Wrench />
                        修复
                      </button>
                    )}
                    <button
                      className="fh-btn primary"
                      disabled={busy}
                      onClick={() => (op === 'download' ? plan(m) : control('model.resume', m))}
                    >
                      {s === 'failed' ? <RotateCcw /> : <Play />}
                      {s === 'failed' ? '重试' : '继续'}
                      {label[op]}
                    </button>
                  </>
                )}
                {m.task && ['queued', 'paused', 'failed', 'done'].includes(s) && (
                  <button className="fh-btn" disabled={busy} onClick={() => control('model.cancel', m)}>
                    {s === 'done' ? <Trash2 /> : <X />}
                    {s === 'done' ? '清除记录' : '取消任务，保留文件'}
                  </button>
                )}
                {s === 'done' &&
                  !m.draft &&
                  !m.download_only &&
                  (!m.category || m.category === 'text') &&
                  m.status === 'installed' &&
                  !info.engine.id &&
                  info.engine.status === 'idle' && (
                    <>
                      {m.supported && (
                        <button className="fh-btn" disabled={busy} onClick={() => configure(m)}>
                          <Settings2 /> 配置启动
                        </button>
                      )}
                      <button className="fh-btn primary" disabled={busy} onClick={() => launch(m)}>
                        {m.supported ? <Play /> : <Download />}
                        {m.supported ? '自动启动' : '安装引擎'}
                      </button>
                    </>
                  )}
              </div>
            </section>
          )
        })}
    </div>
  )
}
