import { useEffect, useState } from 'react'
import {
  call,
  pollVisible,
  type LocalModel,
  type Advice,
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
  shareSummary,
  withNodeEstimate,
  type SharedLaunch,
} from './share'
import { ShareInput } from './ShareInput'
import { Updates } from './Updates'
import { activeDownload, fmt, InstallPlan, left, insufficientSpace } from './Downloads'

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
          ← 返回分享配置并重新检查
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
  const title = {
    checking: planning ? '正在用本机引擎核对参数…' : '正在检查运行环境…',
    ready: '原配置可用',
    missing: '需补齐模型或组件',
    adapt: '可按本机资源调整',
    blocked: '暂不能按原配置运行',
  }[status]
  return (
    <div className="fh-import">
      {back && (
        <div>
          <button className="fh-text" onClick={back}>
            ← 返回社区配置
          </button>
        </div>
      )}
      {change && <ShareInput text={text} change={change} image={image} />}
      {text.trim() && !s && (
        <span role="alert" className="fh-error">
          无法识别，请检查配置码是否完整、链接域名和版本是否正确。
        </span>
      )}
      {s && (
        <>
          <section>
            <strong>{models[s.id].slice(0, 2).join(' · ')}</strong>
            <div>
              {s.cards} 张显卡 · 上下文{' '}
              {s.options.context && s.options.context % 1024 === 0
                ? s.options.context / 1024 + 'K'
                : s.options.context}{' '}
              · 并发 {s.options.concurrency}
            </div>
            <details
              key={s.code}
              open={wrongModel || wrongDraft || build?.state === 'different' || !s.revision}
            >
              <summary>启动参数与版本</summary>
              <div>{shareSummary(s)}</div>
              {s.revision ? (
                <div title={s.revision}>
                  主模型 · {s.revision.slice(0, 12)}
                  {wrongModel && `　 本机 · ${m?.managed ? m.revision?.slice(0, 12) : '未核对'}`}
                </div>
              ) : (
                <div>权重版本未知，仅供参数参考。请先核对模型和量化精度。</div>
              )}
              {s.draftRevision && (
                <div title={s.draftRevision}>
                  草稿 · {s.draftRevision.slice(0, 12)}
                  {wrongDraft && '　 本机 · ' + (draft?.managed ? draft.revision?.slice(0, 12) : '未核对')}
                </div>
              )}
              {build && (
                <div>
                  分享引擎 · {build.sent}　{fit?.package ? '待安装' : '本机'} · {build.local}
                </div>
              )}
            </details>
            {build?.state === 'different' && (
              <div className="fh-upgrade" role="status">
                <small className="fh-build-warning">
                  {build.order === 1
                    ? fit?.package
                      ? '待安装的引擎比分享版本旧，建议先检查更新。'
                      : '本机引擎比分享版本旧，建议检查更新并升级。若通过兼容性检查，也可使用当前版本。'
                    : build.order === -1
                      ? (fit?.package ? '待安装的引擎' : '本机引擎') + '比分享版本新，无需降级。'
                      : '引擎版本号相同，源码提交不同，速度和输出可能有差异。'}
                </small>
                {build.order !== -1 && localBuild?.version && (
                  <button
                    className="fh-btn"
                    disabled={busy}
                    onClick={() => setUpdating({ code: s.code, version: localBuild.version })}
                  >
                    查看引擎更新
                  </button>
                )}
              </div>
            )}
            {!checking && !planning && build?.state === 'unknown' && (
              <small>引擎版本信息不全，仅核对本机支持的参数。</small>
            )}
          </section>
          {!m ? (
            <div role="alert">未找到同一模型和量化精度，请检查模型库或更新 Hub。不会自动改用相近权重。</div>
          ) : (
            <>
              <section aria-live="polite" data-match={status}>
                <strong>{title}</strong>
                <div>
                  {decoded?.peak ? '分享方估算' : s.peak ? '原记录缺少预算，按本机全显存估算' : '分享方'} ·{' '}
                  {s.cards} 卡 × {s.peak ? gib(s.peak) : '显存未知'} · 主存 {s.host ? gib(s.host) : '未知'}
                </div>
                {capacity && (
                  <div>
                    本机预算 ·{' '}
                    {capacity.gpus
                      ?.slice(0, s.cards)
                      .map((g) => 'SM' + g.sm + ' ' + gib(g.available))
                      .join(' + ')}{' '}
                    · 主存 {gib(capacity.host_mib ?? 0)}
                  </div>
                )}
                {!m.supported && ready && fit?.package && (
                  <div>将先安装 {m.engine}，复核引擎能力后再下载权重。</div>
                )}
                {storageBlocked && !adapted && (
                  <div className="fh-error">请检查模型库文件夹及可用磁盘空间。</div>
                )}
                {issues.map((v) => (
                  <div className={adapted ? '' : 'fh-error'} key={v}>
                    {v}
                  </div>
                ))}
                {review?.error && <div className="fh-error">{review.error}</div>}
                {plan && review?.preview && (
                  <div>
                    本机方案 · {review.preview.devices.length} 卡 × {gib(plan.estimate_mib.peak)}
                    {' · 主存 ' + gib(plan.estimate_mib.host)}
                    {' · ' + (plan.mode === 'gpu' ? '全显存' : '混推')}
                  </div>
                )}
                {adapted &&
                  review?.changes &&
                  (review.changes.length ? (
                    <table className="fh-diff">
                      <thead>
                        <tr>
                          <th>调整项</th>
                          <th>分享配置</th>
                          <th>本机推荐</th>
                        </tr>
                      </thead>
                      <tbody>
                        {review.changes.map(([field, from, to]) => (
                          <tr key={field}>
                            <td>{field}</td>
                            <td>{from}</td>
                            <td>{to}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  ) : (
                    <div>本机实际估算可运行，启动参数保持一致。</div>
                  ))}
              </section>
              {ready && measure && (
                <label className="fh-replay-option">
                  <input
                    type="checkbox"
                    checked={measure.enabled}
                    onChange={(e) => measure.toggle(e.target.checked)}
                  />
                  启动后自动测速并对比，共 4 轮，每轮最多 128 token。请保持页面打开，结果不会自动上传。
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
                !planning && (
                  <small>
                    {m.name} · {installed ? '主模型已安装' : '主模型预计还需下载 ' + fmt(left(m))}
                    {needsDraft && draft ? ' · 草稿还需 ' + fmt(left(draft)) : ''}
                  </small>
                )
              )}
              <div className="fh-row">
                {!checking && !planning && !ready && (
                  <>
                    {idle && info.guided && (
                      <button className="fh-btn" disabled={busy} onClick={refresh}>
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
                    {wrongModel || wrongDraft ? '仅参考参数，手动配置' : '检查本机启动方案'}
                  </button>
                )}
                {adapted && review?.preview && (
                  <button
                    className="fh-btn primary"
                    disabled={busy}
                    onClick={() =>
                      run(m, { plan_id: review.preview!.plan_id, candidate: review.candidate ?? 0 })
                    }
                  >
                    按本机推荐运行
                  </button>
                )}
              </div>
            </>
          )}
        </>
      )}
    </div>
  )
}
