import { useEffect, useState } from 'react'
import { call, pollVisible, type LocalModel, type Preflight, type StudioState } from './api'
import { assess, models, parseShare, shareSummary, type SharedLaunch } from './share'

const gib = (mib: number) => (mib / 1024).toFixed(1) + ' GiB'

function Resources({ shared }: { shared: SharedLaunch }) {
  const [result, show] = useState<Preflight>()
  useEffect(
    () =>
      pollVisible(
        (signal) => call('model.preflight', { id: shared.id }, signal),
        (next) => {
          if (next.checking) return 350
          show(next)
        },
        (e) => {
          show({ warning: String(e) })
          return false
        },
      ),
    [shared.id],
  )
  const issues = result && assess(shared, result)
  return (
    <section aria-live="polite">
      <strong>
        {!issues
          ? '正在检查引擎与显卡…'
          : issues.length
            ? '需要核对运行条件'
            : '资源初筛通过，启动前还需规划'}
      </strong>
      {shared.peak > 0 && (
        <div>
          分享方估算 · {shared.cards} 卡 × {gib(shared.peak)} 峰值 · 主存 {gib(shared.host)}
        </div>
      )}
      {result?.gpus?.length && result.host_mib != null ? (
        <div>
          节点预算 ·{' '}
          {result.gpus
            .slice(0, shared.cards)
            .map((g) => 'SM' + g.sm + ' ' + gib(g.available))
            .join(' + ')}{' '}
          · 主存 {gib(result.host_mib)}
        </div>
      ) : null}
      {issues?.map((v) => (
        <div className="fh-error" key={v}>
          {v}
        </div>
      ))}
    </section>
  )
}

export function ShareImport({
  text,
  change,
  info,
  busy,
  downloading,
  download,
  runtime,
  preview,
}: {
  text: string
  change: (value: string) => void
  info: StudioState
  busy: boolean
  downloading: boolean
  download: (m: LocalModel) => void
  runtime: () => void
  preview: (m: LocalModel, s: SharedLaunch) => void
}) {
  const s = parseShare(text)
  const m =
    s &&
    info.models.find(
      (m) =>
        m.id === s.id &&
        m.engine === s.options.engine &&
        (m.quant === models[s.id][1] || (m.local && m.quant === 'Safetensors')),
    )
  const installed = m?.status === 'installed'
  const remaining = m ? Math.max(0, m.size - m.bytes) : 0
  const short = info.free_bytes != null && remaining > info.free_bytes
  const canDownload = m && !m.local && ['available', 'paused'].includes(m.status)
  return (
    <div className="fh-import">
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
              <div>分享方使用外部权重，无法核对版本，以下为同系列参考配置。</div>
            )}
          </section>
          {!m ? (
            <div role="alert">当前模型库没有相匹配的权重，请检查模型目录或更新 Hub。</div>
          ) : (
            <>
              <section>
                <strong>
                  {installed
                    ? '已安装'
                    : m.local || m.status === 'invalid'
                      ? '请检查权重完整性'
                      : m.status === 'verifying'
                        ? '正在校验'
                        : '还需下载 ' + gib(remaining / 2 ** 20)}{' '}
                  · {m.repo || m.name}
                </strong>
                {s.revision && (m.revision !== s.revision || (installed && !m.managed)) && (
                  <div className="fh-error">本机版本不同或无法验证。仅使用本机目录提供的权重。</div>
                )}
                {m.revision && !m.local && <div>目录版本 · {m.revision.slice(0, 12)}</div>}
                {canDownload && short && <div className="fh-error">节点磁盘空间不足。</div>}
                {s.options.speculative === 'dflash2' && (
                  <div>
                    另需匹配的 DFlash2 草稿权重，配置到节点的 FASTLLM_HUB_{m.engine.toUpperCase()}
                    _DFLASH_DIR。
                  </div>
                )}
              </section>
              {m.supported ? (
                <Resources key={s.code} shared={s} />
              ) : (
                <div>尚未安装 {m.engine}，请先在运行管理中安装兼容引擎。</div>
              )}
              <div className="fh-row">
                {!m.supported && (
                  <button className="fh-btn" onClick={runtime}>
                    前往运行管理
                  </button>
                )}
                {canDownload && (
                  <button
                    className="fh-btn primary"
                    disabled={busy || downloading || short}
                    onClick={() => download(m)}
                  >
                    {m.status === 'paused' ? '继续下载' : '从 ModelScope 下载'}
                  </button>
                )}
                {installed && m.supported && (
                  <button className="fh-btn primary" disabled={busy} onClick={() => preview(m, s)}>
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
