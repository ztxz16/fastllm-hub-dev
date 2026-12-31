import { Fragment, useEffect, useState } from 'react'
import {
  ArrowLeft,
  ArrowLeftRight,
  ChevronDown,
  CircleAlert,
  CircleCheck,
  Download,
  Layers3,
  LoaderCircle,
  Play,
  RefreshCw,
  SlidersHorizontal,
} from 'lucide-react'
import { draftLabel, precisionLabel } from '../vendor/fastllm-bench/core/share.js'
import {
  call,
  pollVisible,
  type LocalModel,
  type Advice,
  type Preflight,
  type SetupOptions,
  type StudioState,
  type LaunchPreview,
  type PlanChoice,
} from './api'
import {
  assess,
  compareEngine,
  differences,
  models,
  parseShare,
  shareCandidates,
  withNodeEstimate,
  type SharedLaunch,
} from './share'
import { ShareInput } from './ShareInput'
import { Updates } from './Updates'
import { activeDownload, fmt, InstallPlan, left, insufficientSpace } from './Downloads'
import './shareImport.css'

const gib = (mib: number) => (mib / 1024).toFixed(1) + ' GiB'

export function checkShared(decoded: ReturnType<typeof parseShare>, info: StudioState, advice?: Advice) {
  const s = decoded && withNodeEstimate(decoded, advice?.models?.[decoded.id])
  const m =
    s &&
    info.models.find((m) => m.id === s.id && m.engine === s.options.engine && m.quant === models[s.id][1])
  const installed = m?.status === 'installed'
  const draft = info.drafts?.find((d) => d.id === m?.draft_id)
  const usesDraft =
    s?.options.speculative === 'dflash2' || (s?.options.speculative === 'dspark' && !!m?.draft_id)
  const needsDraft = usesDraft && draft?.status !== 'installed'
  const wrongModel = !!(s?.revision && m && (m.revision !== s.revision || (installed && !m.managed)))
  const wrongDraft = !!(
    s?.draftRevision &&
    (!usesDraft || draft?.revision !== s.draftRevision || (draft.status === 'installed' && !draft.managed))
  )
  const canDraft = draft && !draft.local && ['available', 'failed', 'paused'].includes(draft.status)
  const canDownload = m && !m.local && ['available', 'paused', 'failed'].includes(m.status)
  const idle = info.engine.status === 'idle' && (!info.setup || info.setup.stage === 'failed')
  const fit = m && advice?.models?.[m.id]
  const capacity = fit?.capacity
  const checking = !!m && info.guided && idle && !advice
  const issues: string[] = []
  if (s && m) {
    if (s.options.vision === 'on' && m.quant.startsWith('GGUF')) issues.push('此 GGUF 权重不支持图片输入。')
    if (wrongModel) issues.push('主模型版本不同或无法验证，请核对权重。不会替换本地文件。')
    if (wrongDraft) issues.push('草稿版本不同或无法验证，请核对配套草稿。')
    if (!idle) issues.push('正在运行或准备其他任务，请先在「运行管理」中停止。')
    else if (advice?.error) issues.push(advice.error)
    else if (fit?.level === 'blocked') issues.push(fit.reason)
    else if (fit && !m.supported && !fit.package) issues.push('缺少可用引擎。')
    else if (capacity) issues.push(...assess(s, { ...capacity, dflash: !needsDraft || !!canDraft }))
    else if (!checking) issues.push('暂时无法检查兼容性。')
    if (!installed && !canDownload)
      issues.push(activeDownload(m) ? '主模型正在处理，完成后可直接运行。' : '请先在模型库检查权重完整性。')
    if (needsDraft && !canDraft && (!capacity || s.options.speculative !== 'dflash2'))
      issues.push('请在模型库检查匹配的推测草稿。')
  }
  const ready = s && m && !checking && !issues.length && advice?.ticket
  return {
    s,
    m,
    installed,
    draft,
    needsDraft,
    canDraft,
    canDownload,
    idle,
    fit,
    capacity,
    checking,
    issues,
    ready,
    wrongModel,
    wrongDraft,
    canPlan: !!(
      s &&
      m?.supported &&
      installed &&
      idle &&
      !checking &&
      !wrongModel &&
      !wrongDraft &&
      !advice?.error &&
      fit?.level !== 'blocked' &&
      (!needsDraft || !ready)
    ),
  }
}

type Review = {
  key: string
  error?: string
  preview?: LaunchPreview
  candidate?: number
  changes?: string[][]
  exact?: boolean
}

// Planning is read-only. Never select a plan belonging to an earlier paste,
// model installation, or capacity check. The backend rechecks it at launch.
function useReview(key: string, code?: string, missingDraft = false) {
  const [review, set] = useState<Review>()
  useEffect(() => {
    set(undefined)
    const shared = code && parseShare(code)
    if (!key || !shared) return
    const candidates = shareCandidates(shared, missingDraft)
    const abort = new AbortController()
    let stop: (() => void) | undefined
    let reason = ''
    const next = async () => {
      const trial = candidates.shift()
      if (!trial || abort.signal.aborted) return
      const failure = (error: unknown) => {
        if (!abort.signal.aborted) {
          reason ||= String(error).replace(/^Error: /, '')
          if (candidates.length) void next()
          else set({ key, error: reason })
        }
        return false as const
      }
      try {
        const { plan_id } = await call(
          'engine.plan',
          {
            id: shared.id,
            options: trial.options,
            single: trial.single,
          },
          abort.signal,
        )
        if (abort.signal.aborted) return
        stop = pollVisible(
          (signal) => call('engine.plan.read', { id: plan_id }, signal),
          (preview) => {
            if (preview.status !== 'ready') return 200
            if (preview.plan_id !== plan_id || preview.engine !== shared.options.engine) {
              set({ key, error: '规划结果已变化，请重新检查。' })
              return
            }
            if (!preview.plans.length) {
              const short = [
                preview.gpu_short_mib && '每卡显存还差 ' + gib(preview.gpu_short_mib),
                preview.host_short_mib && '主存还差 ' + gib(preview.host_short_mib),
              ]
                .filter(Boolean)
                .join('，')
              failure(short || '当前设备无法满足分享参数。')
              return
            }
            const diffs = preview.plans.map((p) =>
              differences(shared, p, preview.devices.length, trial.options),
            )
            const match = diffs.findIndex((d) => d.length === 0)
            const candidate = Math.max(0, match)
            set({ key, preview, candidate, changes: diffs[candidate], exact: trial.original && match >= 0 })
          },
          failure,
        )
      } catch (e) {
        failure(e)
      }
    }
    const timer = setTimeout(next, 250)
    const expiry = setTimeout(() => {
      abort.abort()
      stop?.()
      set({ key, error: '本机方案已过期，请重新检查。' })
    }, 270000)
    return () => {
      clearTimeout(timer)
      clearTimeout(expiry)
      abort.abort()
      stop?.()
    }
  }, [key, code, missingDraft])
  return review?.key === key ? review : undefined
}

function tokens(value?: number) {
  if (!value) return '自动'
  return value === 1048576 ? '1M' : value % 1024 ? value.toLocaleString() : value / 1024 + 'K'
}

function SharedModel({
  s,
  change,
  back,
}: {
  s: SharedLaunch
  change?: (value: string) => void
  back?: () => void
}) {
  const [name] = models[s.id]
  return (
    <div className="si-model">
      <div className="si-identity">
        <span className="si-mark">
          <Layers3 />
        </span>
        <div>
          <h3>{name}</h3>
          <span>{precisionLabel(s)}</span>
        </div>
        {back ? (
          <button className="fh-text" onClick={back}>
            <ArrowLeft />
            返回社区配置
          </button>
        ) : (
          change && (
            <button className="fh-text" onClick={() => change('')}>
              <ArrowLeftRight />
              更换配置
            </button>
          )
        )}
      </div>
      <dl className="si-facts">
        <div>
          <dt>上下文</dt>
          <dd>{tokens(s.options.context)}</dd>
        </div>
        <div>
          <dt>并发</dt>
          <dd>{s.options.concurrency}</dd>
        </div>
        <div>
          <dt>部署方式</dt>
          <dd>
            {s.cards === 1 ? '单卡' : '双卡'}
            {s.mode === 'gpu' ? '全显存' : '混推'}
          </dd>
        </div>
        <div>
          <dt>推测解码</dt>
          <dd>{draftLabel(s)}</dd>
        </div>
      </dl>
    </div>
  )
}

function Resource({ label, need, available }: { label: string; need: number; available?: number }) {
  const known = need > 0 && available != null
  return (
    <div className="si-resource" data-over={known && need > available}>
      <div>
        <span>{label}</span>
        <span>
          <b>{need ? gib(need) : '未知'}</b> / {available == null ? '未知' : gib(available)}
        </span>
      </div>
      {known && (
        <span aria-hidden="true">
          <i style={{ width: Math.min(100, (100 * need) / (available || 1)) + '%' }} />
        </span>
      )}
    </div>
  )
}

function Parameters({
  s,
  m,
  draft,
  build,
  pending,
  wrongModel,
  wrongDraft,
  capacity,
}: {
  s: SharedLaunch
  m?: LocalModel | null
  draft?: LocalModel
  build: ReturnType<typeof compareEngine>
  pending: boolean
  wrongModel: boolean
  wrongDraft: boolean
  capacity?: Preflight
}) {
  const o = s.options
  const format = (value?: string) => (value && value !== 'auto' ? value.toUpperCase() : '自动')
  const revision = (model?: LocalModel | null) =>
    model?.managed && model.revision ? model.revision.slice(0, 12) : '未核对'
  const fields: [string, string | number | undefined][] = [
    ['计算精度', format(o.precision)],
    ['KV 精度', format(o.kv)],
    ['前缀缓存', o.prefix_cache === 'on' ? '开启' : '关闭'],
    ['预填充分块', tokens(o.chunk)],
    ['内存管理', o.memory === 'strict' ? '严格模式' : o.memory === 'pooled' ? '内存池' : '自动'],
    ['并行方式', s.cards === 1 ? '单卡' : format(o.parallel)],
    ['草稿长度', s.draft],
    ['草稿阈值', s.draft && o.engine !== 'fastmuse' ? (o.threshold ?? '自动') : undefined],
    ['场景', o.profile && (o.profile === 'long' ? '长上下文' : o.profile === 'api' ? '多并发' : '高速')],
    ['常驻 KV', o.resident && tokens(o.resident)],
    ['图片输入', o.vision && (o.vision === 'on' ? '开启' : '关闭')],
    ['N-gram', o.engram && (o.engram === 'cpu' ? '主存' : '磁盘按需')],
    ['CPU 线程', o.threads],
    ['混推策略', o.offload && (o.offload === 'allow' ? '允许' : '关闭')],
    ['每卡显存上限', o.gpu_mib && gib(o.gpu_mib)],
    ['主存上限', o.host_mib && gib(o.host_mib)],
  ]
  return (
    <details className="si-fold">
      <summary>
        <SlidersHorizontal />
        启动参数与版本
        <ChevronDown />
      </summary>
      <dl className="si-options">
        {fields
          .filter(([, v]) => !!v)
          .map(([name, value]) => (
            <Fragment key={name}>
              <dt>{name}</dt>
              <dd>{value}</dd>
            </Fragment>
          ))}
      </dl>
      <dl className="si-versions">
        {capacity?.gpus?.map((gpu, i) => (
          <Fragment key={i}>
            <dt>显卡 {i + 1} 可用</dt>
            <dd>
              SM{gpu.sm} · {gib(gpu.available)}
            </dd>
          </Fragment>
        ))}
        <dt>主模型版本</dt>
        <dd title={s.revision ?? undefined}>
          {s.revision?.slice(0, 12) ?? '未知'}
          {wrongModel && ' · 本机 ' + revision(m)}
        </dd>
        {s.draftRevision && (
          <>
            <dt>草稿版本</dt>
            <dd title={s.draftRevision}>
              {s.draftRevision.slice(0, 12)}
              {wrongDraft && ' · 本机 ' + revision(draft)}
            </dd>
          </>
        )}
        <dt>分享引擎</dt>
        <dd>
          {o.engine} · {build.sent}
        </dd>
        <dt>{pending ? '待安装引擎' : '本机引擎'}</dt>
        <dd>{build.local}</dd>
      </dl>
      <code>{s.code}</code>
    </details>
  )
}

function diffValue(field: string, value: string) {
  if (['上下文', '常驻 KV', '预填充分块'].includes(field) && /^\d+$/.test(value)) return tokens(Number(value))
  return ['计算精度', 'KV 精度'].includes(field) ? value.toUpperCase() : value
}

export function ShareImport({
  text,
  image,
  change,
  back,
  measure,
  info,
  busy,
  download,
  runtime,
  preview,
  run,
  advice,
  refresh,
  start,
  close,
}: {
  advice?: Advice
  refresh: () => void
  start: (m: LocalModel, ticket: string, o: SetupOptions) => void
  close: () => void
  text: string
  image?: File
  change?: (value: string) => void
  back?: () => void
  measure?: { enabled: boolean; toggle: (v: boolean) => void }
  info: StudioState
  busy: boolean
  download: (m: LocalModel, includeDraft?: boolean) => void
  runtime: () => void
  preview: (m: LocalModel, s: SharedLaunch) => void
  run: (m: LocalModel, selection: PlanChoice) => void
}) {
  const [updating, setUpdating] = useState<{ code: string; version: string }>()
  const decoded = parseShare(text)
  const {
    s,
    m,
    installed,
    draft,
    needsDraft,
    canDraft,
    canDownload,
    idle,
    fit,
    capacity,
    checking,
    issues,
    ready: eligible,
    canPlan,
    wrongModel,
    wrongDraft,
  } = checkShared(decoded, info, advice)
  const showUpdates = updating && updating.code === s?.code
  const key =
    canPlan && s && !showUpdates
      ? [s.code, advice?.ticket, m?.revision, draft?.revision, draft?.status, m?.file].join('|')
      : ''
  const review = useReview(key, decoded?.code, needsDraft)
  const planning = !!key && !review
  const ready = eligible && (!key || review?.exact)
  const plan = review?.preview?.plans[review.candidate ?? 0]
  const adapted = !!plan && !ready
  const missing = !installed || needsDraft || !m?.supported
  const storageBlocked = !!(
    m &&
    (insufficientSpace(info, m) || (needsDraft && draft && insufficientSpace(info, draft)))
  )
  const localBuild = review?.preview?.engine_build ?? fit?.engine_build ?? fit?.package
  const build = s && compareEngine(s, localBuild)
  if (showUpdates && s && updating && s.engineBuild) {
    return (
      <div className="fh-import">
        <button
          className="fh-text"
          onClick={() => {
            setUpdating(undefined)
            refresh()
          }}
        >
          <ArrowLeft />
          返回分享配置并重新检查
        </button>
        <section>
          <strong>更新中心 · {s.options.engine}</strong>
          <div>
            分享引擎 · {build?.sent}　{fit?.package ? '待安装' : '本机'} · v{updating.version}
          </div>
          <Updates
            idle={idle}
            target={{ engine: models[s.id][2], version: updating.version, requested: s.engineBuild }}
          />
        </section>
      </div>
    )
  }
  const status =
    checking || planning
      ? 'checking'
      : adapted
        ? 'adapt'
        : !ready || storageBlocked
          ? 'blocked'
          : missing
            ? 'missing'
            : 'ready'
  const StatusIcon = {
    checking: LoaderCircle,
    ready: CircleCheck,
    missing: Download,
    adapt: SlidersHorizontal,
    blocked: CircleAlert,
  }[status]
  if (!s)
    return (
      <div className="fh-import">
        {back && (
          <button className="fh-text" onClick={back}>
            <ArrowLeft />
            返回社区配置
          </button>
        )}
        {change && <ShareInput text={text} change={change} image={image} />}
        {text.trim() && (
          <span role="alert" className="fh-error">
            无法识别，请检查配置码是否完整、链接域名和版本是否正确。
          </span>
        )}
      </div>
    )
  const cards = review?.preview?.devices.length || s.cards
  const available = capacity?.gpus?.slice(0, cards)
  const memory =
    review?.preview?.gpu_mib ??
    (available?.length === cards ? Math.min(...available.map((g) => g.available)) : undefined)
  const peak = plan?.estimate_mib.peak ?? s.peak
  const host = plan?.estimate_mib.host ?? s.host
  const changed = review?.changes
  const downloadParts = [!installed && '主模型', needsDraft && '草稿', !m?.supported && '引擎'].filter(
    Boolean,
  )
  const title = {
    checking: planning ? '正在核对启动参数…' : '正在检查运行环境…',
    ready: '本机可按原配置运行',
    missing: '运行前需下载' + downloadParts.join('、'),
    adapt: changed?.length ? '建议调整以下参数' : '本机方案可运行',
    blocked: !m ? '模型库中没有匹配的权重' : storageBlocked ? '下载空间或目录不可用' : '暂不能按原配置运行',
  }[status]
  return (
    <div className="fh-import si-review" key={s.code}>
      <SharedModel s={s} change={change} back={back} />
      <div className="si-check" data-match={status}>
        <div className="si-status" role="status">
          <StatusIcon className={status === 'checking' ? 'fh-spin' : ''} />
          <strong>{title}</strong>
        </div>
        {!m && <div role="alert">请检查模型库或更新 Hub。不会自动改用相近权重。</div>}
        {m && (
          <>
            {storageBlocked && !ready && !adapted && <div>请检查模型库文件夹及可用磁盘空间。</div>}
            {issues.map((v) => (
              <div key={v}>{v}</div>
            ))}
            {review?.error && <div>{review.error}</div>}
            {adapted &&
              changed &&
              (changed.length ? (
                <table className="fh-diff">
                  <thead>
                    <tr>
                      <th>调整项</th>
                      <th>分享配置</th>
                      <th>本机推荐</th>
                    </tr>
                  </thead>
                  <tbody>
                    {changed.map(([field, from, to]) => (
                      <tr key={field}>
                        <td>{field}</td>
                        <td>{diffValue(field, from)}</td>
                        <td>{diffValue(field, to)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              ) : (
                <div>本机估算可运行，启动参数保持一致。</div>
              ))}
          </>
        )}
      </div>
      {m && (capacity || plan || s.peak > 0 || s.host > 0) && (
        <div className="si-capacity">
          <div className="si-caption">
            <span>
              {plan
                ? adapted
                  ? '推荐方案'
                  : '本机方案'
                : decoded?.peak
                  ? '分享配置'
                  : s.peak
                    ? '本机全显存估算'
                    : '分享配置'}
            </span>
            <span>预计用量 / 可用预算</span>
          </div>
          <div className="si-meters">
            <Resource label={cards > 1 ? '每卡显存' : '显存'} need={peak} available={memory} />
            <Resource label="主存" need={host} available={review?.preview?.host_mib ?? capacity?.host_mib} />
          </div>
        </div>
      )}
      {!s.revision && (
        <div className="si-note">
          请核对模型和精度，分享码未记录{build?.state === 'unknown' ? '权重和引擎' : '权重'}版本。
        </div>
      )}
      {build?.state === 'different' && (
        <div className="si-note" role="status">
          <span>
            {build.order === 1
              ? fit?.package
                ? '待安装的引擎比分享版本旧，建议先检查更新。'
                : '本机引擎比分享版本旧，建议检查更新。兼容时也可以直接运行。'
              : build.order === -1
                ? (fit?.package ? '待安装的引擎' : '本机引擎') + '比分享版本新，无需降级。'
                : '引擎版本号相同，源码提交不同，速度和输出可能有差异。'}
          </span>
          {build.order !== -1 && localBuild?.version && (
            <button
              className="fh-text"
              disabled={busy}
              onClick={() => setUpdating({ code: s.code, version: localBuild.version })}
            >
              查看引擎更新
            </button>
          )}
        </div>
      )}
      {!checking && !planning && s.revision && build?.state === 'unknown' && m && (
        <small>引擎版本信息不全，仅核对本机支持的参数。</small>
      )}
      {build && (
        <Parameters
          s={s}
          m={m}
          draft={draft}
          build={build}
          pending={!!fit?.package}
          wrongModel={wrongModel}
          wrongDraft={wrongDraft}
          capacity={capacity}
        />
      )}
      {m && (
        <>
          {ready && measure && (
            <label className="fh-replay-option">
              <input
                type="checkbox"
                checked={measure.enabled}
                onChange={(e) => measure.toggle(e.target.checked)}
              />
              <span>
                启动后自动测速并对比
                <small>共 4 轮，每轮最多 128 token。请保持页面打开，结果不会自动上传。</small>
              </span>
            </label>
          )}
          {ready ? (
            <InstallPlan
              key={s.code + String(needsDraft) + m.status}
              model={m}
              info={info}
              repair={false}
              disabled={busy || storageBlocked}
              advice={advice}
              start={start}
              close={close}
              runtime={runtime}
              includeDraft={needsDraft}
              shared={{
                revision: s.revision ?? undefined,
                draft_revision: s.draftRevision ?? undefined,
                options: s.options,
                mode: s.mode,
                peak: s.peak,
                host: s.host,
                draft: s.draft,
              }}
            />
          ) : (
            !checking &&
            !planning &&
            !adapted &&
            !wrongModel &&
            !wrongDraft &&
            (canDownload || (needsDraft && canDraft)) && (
              <small>
                {canDownload && '主模型还需下载 ' + fmt(left(m))}
                {needsDraft &&
                  canDraft &&
                  draft &&
                  (canDownload ? ' · ' : '') + '草稿还需下载 ' + fmt(left(draft))}
              </small>
            )
          )}
          <div className="fh-row si-actions">
            {!checking && !planning && !ready && (
              <>
                {idle && info.guided && (
                  <button className="fh-text" disabled={busy} onClick={refresh}>
                    <RefreshCw />
                    重新检查
                  </button>
                )}
                {(!m.supported || !idle) && (
                  <button className="fh-btn" onClick={runtime}>
                    运行管理
                  </button>
                )}
                {canDownload && !wrongModel && !wrongDraft && (
                  <button className="fh-btn" disabled={busy} onClick={() => download(m, !!needsDraft)}>
                    仅下载权重
                  </button>
                )}
                {installed && needsDraft && canDraft && draft && !wrongDraft && !wrongModel && (
                  <button className="fh-btn" disabled={busy} onClick={() => download(draft)}>
                    单独下载草稿
                  </button>
                )}
              </>
            )}
            {installed && m.supported && !needsDraft && idle && !checking && !planning && !ready && (
              <button className="fh-btn" disabled={busy} onClick={() => preview(m, s)}>
                {wrongModel || wrongDraft ? '仅参考参数，手动配置' : '调整参数'}
              </button>
            )}
            {adapted && review?.preview && (
              <button
                className="fh-btn primary"
                disabled={busy}
                onClick={() => run(m, { plan_id: review.preview!.plan_id, candidate: review.candidate ?? 0 })}
              >
                <Play />
                按本机推荐运行
              </button>
            )}
          </div>
        </>
      )}
    </div>
  )
}
