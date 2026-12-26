import type { LocalModel, Advice, SetupOptions, StudioState } from './api'
import { assess, models, parseShare, shareSummary, withNodeEstimate, type SharedLaunch } from './share'
import { activeDownload, fmt, InstallPlan, left } from './Downloads'

const gib = (mib: number) => (mib / 1024).toFixed(1) + ' GiB'

export function checkShared(decoded: ReturnType<typeof parseShare>, info: StudioState, advice?: Advice) {
  const s = decoded && withNodeEstimate(decoded, advice?.models?.[decoded.id])
  const m =
    s &&
    info.models.find(
      (m) =>
        m.id === s.id &&
        m.engine === s.options.engine &&
        (m.quant === models[s.id][1] || (m.local && m.quant === 'Safetensors')),
    )
  const installed = m?.status === 'installed'
  const draft = info.drafts?.find((d) => d.id === m?.draft_id)
  const needsDraft = s?.options.speculative === 'dflash2' && draft?.status !== 'installed'
  const canDraft = draft && !draft.local && ['available', 'failed', 'paused'].includes(draft.status)
  const canDownload = m && !m.local && ['available', 'paused', 'failed'].includes(m.status)
  const idle = info.engine.status === 'idle' && (!info.setup || info.setup.stage === 'failed')
  const fit = m && advice?.models?.[m.id]
  const capacity = fit?.capacity
  const checking = !!m && info.guided && idle && !advice
  const issues: string[] = []
  if (s && m) {
    if (s.revision && (m.revision !== s.revision || (installed && !m.managed)))
      issues.push('版本不同或无法验证。请手动核对本机权重。')
    if (!idle) issues.push('当前节点正在运行或准备其他任务，请先停止或连接其他节点。')
    else if (advice?.error) issues.push(advice.error)
    else if (fit?.level === 'blocked') issues.push(fit.reason)
    else if (fit && !m.supported && !fit.package) issues.push('当前节点缺少可用引擎。')
    else if (capacity) issues.push(...assess(s, { ...capacity, dflash: !needsDraft || !!canDraft }))
    else if (!checking) issues.push('暂时无法检查此节点的兼容性。')
    if (!installed && !canDownload)
      issues.push(activeDownload(m) ? '主模型正在处理，完成后可直接运行。' : '请先在模型库检查权重完整性。')
    if (needsDraft && !canDraft && !capacity) issues.push('请在模型库检查 DFlash2 草稿。')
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
  }
}

export function ShareImport({
  text,
  change,
  back,
  measure,
  info,
  busy,
  download,
  runtime,
  preview,
  advice,
  refresh,
  start,
  nodes,
  close,
}: {
  advice?: Advice
  refresh: () => void
  start: (m: LocalModel, ticket: string, o: SetupOptions) => void
  nodes: () => void
  close: () => void
  text: string
  change?: (value: string) => void
  back?: () => void
  measure?: { enabled: boolean; toggle: (v: boolean) => void }
  info: StudioState
  busy: boolean
  download: (m: LocalModel, includeDraft?: boolean) => void
  runtime: () => void
  preview: (m: LocalModel, s: SharedLaunch) => void
}) {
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
    ready,
  } = checkShared(decoded, info, advice)
  return (
    <div className="fh-import">
      {back && (
        <div>
          <button className="fh-text" onClick={back}>
            ← 返回社区配置
          </button>
        </div>
      )}
      {change && (
        <>
          <label>
            粘贴测速配置码或扫码得到的链接
            <textarea
              autoFocus
              maxLength={256}
              rows={3}
              spellCheck={false}
              placeholder="FLH2-…"
              value={text}
              onFocus={(e) => e.currentTarget.select()}
              onChange={(e) => change(e.target.value)}
            />
          </label>
          <small>仅检查当前推理节点。粘贴不会下载文件、启动模型或执行命令。</small>
        </>
      )}
      {text.trim() && !s && (
        <span role="alert" className="fh-error">
          无法识别，请检查配置码是否完整、链接域名和版本是否正确。
        </span>
      )}
      {s && (
        <>
          <section>
            <strong>{models[s.id].slice(0, 2).join(' · ')}</strong>
            <div>{shareSummary(s)}</div>
            {s.revision ? (
              <div title={s.revision}>分享版本 · {s.revision.slice(0, 12)}</div>
            ) : (
              <div>原记录缺少可核对的权重版本，以下为同系列参考配置。</div>
            )}
          </section>
          {!m ? (
            <div role="alert">当前模型库没有相匹配的权重，请检查模型目录或更新 Hub。</div>
          ) : (
            <>
              <section aria-live="polite">
                <strong>
                  {checking ? '正在检查推理节点…' : issues.length ? '暂不能按原配置运行' : '资源初筛通过'}
                </strong>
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
                {issues.map((v) => (
                  <div className="fh-error" key={v}>
                    {v}
                  </div>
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
                  disabled={busy}
                  advice={advice}
                  start={start}
                  close={close}
                  runtime={runtime}
                  nodes={nodes}
                  includeDraft={needsDraft}
                  shared={{
                    revision: s.revision ?? undefined,
                    options: s.options,
                    mode: s.mode,
                    peak: s.peak,
                    host: s.host,
                    draft: s.draft,
                  }}
                />
              ) : (
                !checking && (
                  <small>
                    {m.name} · {installed ? '主模型已安装' : '主模型预计还需下载 ' + fmt(left(m))}
                    {needsDraft && draft ? ' · 草稿还需 ' + fmt(left(draft)) : ''}
                  </small>
                )
              )}
              <div className="fh-row">
                {!checking && !ready && (
                  <>
                    {idle && info.guided && (
                      <button className="fh-btn" disabled={busy} onClick={refresh}>
                        重新检查
                      </button>
                    )}
                    <button className="fh-btn" onClick={nodes}>
                      连接节点
                    </button>
                    {!m.supported && (
                      <button className="fh-btn" onClick={runtime}>
                        运行管理
                      </button>
                    )}
                    {canDownload && (
                      <button className="fh-btn" disabled={busy} onClick={() => download(m, !!needsDraft)}>
                        查看其他安装方案
                      </button>
                    )}
                    {installed && needsDraft && canDraft && draft && (
                      <button className="fh-btn" disabled={busy} onClick={() => download(draft)}>
                        单独下载草稿
                      </button>
                    )}
                  </>
                )}
                {installed && m.supported && !needsDraft && (
                  <button className="fh-btn" disabled={busy} onClick={() => preview(m, s)}>
                    检查本机启动方案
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
