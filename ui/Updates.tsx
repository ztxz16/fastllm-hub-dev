import { useState, useEffect } from 'react'
import { call, pollVisible, type EngineBuild, type ReleaseAction, type ReleaseState } from './api'
import { compareVersions } from './share'

const labelFor = (name: string) =>
  (
    ({ 'fastagent-studio': 'FastAgent Studio', 'fastllm-hub': 'FastLLM Hub', models: '模型目录' }) as Record<
      string,
      string
    >
  )[name] ?? name.replace(/-sm(\d+)$/, ' · SM$1')

export function Updates({
  idle,
  target,
}: {
  idle: boolean
  target?: { engine: string; version: string; requested: EngineBuild }
}) {
  const [s, set] = useState<ReleaseState>()
  const [failure, error] = useState('')
  const [readError, report] = useState('')
  const [pending, wait] = useState(false)
  const [feed, list] = useState<ReleaseState['result']>()
  const [details, showDetails] = useState(false)
  const [confirmation, confirm] = useState<{
    action: 'all' | 'install' | 'rollback'
    id: string
    title: string
    digest?: string
  }>()
  useEffect(() => {
    if (pending) return
    return pollVisible(
      (signal) => call('release.state', null, signal),
      (v) => {
        set(v)
        report('')
        if (v.result?.available || v.result?.portable) list(v.result)
        if (v.busy) return 700
      },
      (e) => report(String(e)),
    )
  }, [pending])
  async function action(action: ReleaseAction, id?: string, digest?: string) {
    confirm(undefined)
    wait(true)
    error('')
    if (action === 'check') list(undefined)
    try {
      set(
        await call('release.run', {
          action,
          id: action === 'all' ? undefined : id,
          digest,
        }),
      )
    } catch (e) {
      error(String(e))
    } finally {
      wait(false)
    }
  }
  const busy = pending || s?.busy
  const slots =
    s?.slots.filter((v) => !target || v.name === target.engine || v.name.startsWith(target.engine + '-sm')) ??
    []
  const installed = slots.find((v) => v.name === s?.result?.slot)?.active?.version
  const expired = !!s?.expires && s.expires * 1000 <= Date.now()
  const available = feed?.available?.filter((p) => {
    const current = slots.find((v) => v.name === p.slot)?.active?.version ?? p.current
    return (
      (!current || compareVersions(p.version, current) === 1) &&
      (!target ||
        (p.kind === 'engine' && p.name === target.engine && compareVersions(p.version, target.version) === 1))
    )
  })
  const upgrades =
    available?.filter((p) => {
      const v = slots.find((s) => s.name === p.slot)
      return (v?.active || p.current) && !(v?.pinned ?? p.pinned) && !(v ? v.failed === p.version : p.failed)
    }) ?? []
  return (
    <div className="fh-releases">
      {!s?.configured ? (
        s ? (
          <>
            <div className="fh-row">
              <b>
                FastLLM Hub {s.hub && 'v' + s.hub}
                {s.portable === 'preview' && ' · 预览版'}
              </b>
              {s.portable && (
                <button className="fh-btn" disabled={busy} onClick={() => action('check')}>
                  {busy ? '检查中…' : '检查更新'}
                </button>
              )}
            </div>
            {target && (
              <small>请下载与本机匹配的 Hub 绿色包，并在发布说明中核对 {target.engine} 版本。</small>
            )}
            {feed?.portable && (
              <>
                <b>
                  {feed.portable.newer
                    ? 'Hub 可更新至 v' + feed.portable.version
                    : '当前频道没有更新的 Hub 绿色包'}
                </b>
                <small>
                  {feed.portable.name} · {(feed.portable.bytes / 1048576).toFixed(1)} MiB
                </small>
                <small style={{ overflowWrap: 'anywhere' }}>SHA-256　{feed.portable.sha256}</small>
              </>
            )}
            <small>
              Linux 绿色包自动选择显卡架构。退出 Hub 后将新版解压到新目录。请保留原目录中的 Agent 数据。
            </small>
            <div className="fh-row">
              <a
                href={
                  s.portable === 'preview'
                    ? 'https://github.com/ztxz16/fastllm-hub/releases/tag/hub-preview'
                    : 'https://github.com/ztxz16/fastllm-hub/releases/latest'
                }
                target="_blank"
                rel="noreferrer"
              >
                GitHub 下载
              </a>
            </div>
          </>
        ) : (
          <small>读取发布配置…</small>
        )
      ) : (
        <>
          <div className="fh-row">
            <b>
              {s.channel === 'stable' ? '稳定版' : '预览版'} · {s.offline ? '离线目录' : 'GitHub'}
              {s.modelscope && ' + ModelScope'}
              {s.sequence ? ' · #' + s.sequence : ''}
            </b>
            <button className="fh-btn" disabled={busy} onClick={() => action('check')}>
              {busy ? '处理中…' : '检查更新'}
            </button>
          </div>
          {!s.offline && s.github && (
            <small>
              {s.github}
              {s.modelscope && ' · 镜像 ' + s.modelscope}
              {feed?.origin && ' · 本次清单来自 ' + feed.origin}
            </small>
          )}
          {s.expires && s.expires * 1000 - Date.now() < 7 * 86400000 && (
            <small role="alert">
              {s.expires * 1000 <= Date.now() ? '本地更新清单已过期' : '本地更新清单即将到期'}（
              {new Date(s.expires * 1000).toLocaleDateString()}），请重新检查更新。已安装的组件可继续使用。
            </small>
          )}
          <small>引擎更新在下次启动模型时生效，当前推理不受影响。更新模型目录不会下载权重。</small>
          {!target && !!upgrades.length && (
            <div className="fh-row">
              <b>
                可更新 {upgrades.length} 项 · 预计下载{' '}
                {(upgrades.reduce((n, p) => n + p.bytes, 0) / 1048576).toFixed(1)} MiB
              </b>
              <button
                className="fh-btn"
                disabled={busy || !idle || expired}
                onClick={() =>
                  confirm({
                    action: 'all',
                    digest: feed?.digest,
                    id: '',
                    title: '更新全部未锁定的已安装组件',
                  })
                }
              >
                全部更新
              </button>
            </div>
          )}
          {!busy && !target && feed?.available && !available?.length && !s.error && (
            <small role="status">本机兼容组件均已是最新版本。</small>
          )}
          {!busy && s.result?.bytes !== undefined && (!s.error || !!s.result.updated?.length) && (
            <small role="status">
              {s.result.current || s.result.updated?.length === 0
                ? '没有需要更新的组件。'
                : `已更新 ${s.result.updated?.length ?? 1} 项，实际下载 ${(s.result.bytes / 1048576).toFixed(2)} MiB。`}
              {s.result.restart && '请从原入口重新启动 Hub。'}
            </small>
          )}
          {slots.map((v) => (
            <div className="fh-row" key={v.name}>
              <span>
                {labelFor(v.name)}　{v.active ? 'v' + v.active.version : '未安装'}
                {v.active?.bundled && ' · 内置'}
                {v.pending ? ' · 待启动验证' : ''}
              </span>
              <div>
                <button
                  className="fh-text"
                  disabled={busy}
                  onClick={() => action(v.pinned ? 'unpin' : 'pin', v.name)}
                >
                  {v.pinned ? '解除锁定' : '锁定版本'}
                </button>
                {!target && v.previous && (
                  <button
                    className="fh-text"
                    disabled={busy || (!idle && v.name === 'models') || v.pinned}
                    onClick={() =>
                      confirm({
                        id: v.name,
                        action: 'rollback',
                        title: '回滚 ' + labelFor(v.name) + ' → ' + v.previous?.version,
                      })
                    }
                  >
                    {v.previous.bundled ? '恢复内置版本' : '回滚到 ' + v.previous.version}
                  </button>
                )}
              </div>
            </div>
          ))}
          {target &&
            !busy &&
            !s.error &&
            s.result?.component === target.engine &&
            installed &&
            compareVersions(installed, target.version) === 1 && (
              <small role="status">已升级到 v{installed}，请返回分享配置重新检查。</small>
            )}
          {available?.map((p) => {
            const cur = slots.find((r) => r.name === p.slot)
            const failed = cur ? cur.failed === p.version : p.failed
            const label = failed ? '重试' : cur?.active || p.current ? '升级' : '安装'
            const matches =
              target && p.version === target.requested.version && p.source === target.requested.source
            return (
              <div className="fh-row" key={p.id}>
                <span>
                  {labelFor(p.name)}　
                  {(cur?.active?.version ?? p.current) && 'v' + (cur?.active?.version ?? p.current) + ' → '}v
                  {p.version}
                  {p.sm ? ' · SM' + p.sm : ''} · {(p.bytes / 1048576).toFixed(2)} MiB
                  {target && p.source && ' · ' + p.source.slice(0, 10)}
                  {target && <small>{matches ? '与分享引擎一致' : '与分享引擎不同，升级后需重新检查'}</small>}
                  {failed && <small role="alert">该版本启动失败，已回退。全部更新将跳过此版本。</small>}
                  {p.runtime?.length ? <small>自动复用已校验的运行库</small> : null}
                </span>
                <button
                  className="fh-btn"
                  disabled={busy || (!idle && p.name === 'models') || (cur?.pinned ?? p.pinned) || expired}
                  onClick={() =>
                    confirm({
                      action: 'install',
                      digest: feed?.digest,
                      id: p.id,
                      title: label + ' ' + p.id + ' v' + p.version,
                    })
                  }
                >
                  {label}
                </button>
                {!cur && p.current && (
                  <button className="fh-text" disabled={busy} onClick={() => action('pin', p.slot)}>
                    锁定当前版本
                  </button>
                )}
              </div>
            )
          })}
          {target && !busy && !expired && available?.length === 0 && !s.error && s.result?.available && (
            <small role="status">当前频道没有适合本机的更新版 {target.engine}。</small>
          )}
          {!target && feed?.available && (
            <div>
              <button className="fh-text" onClick={() => showDetails(!details)}>
                {details ? '收起' : '查看'}本机组件（{feed.available.length}）
              </button>
              {details &&
                feed.available.map((p) => {
                  const slot = slots.find((s) => s.name === p.slot)
                  const current = slot?.active?.version ?? p.current
                  if (!current || available?.includes(p)) return null
                  return (
                    <div key={p.id} className="fh-row">
                      <span>
                        {labelFor(p.slot)}　v{current}
                        {!slot || slot.active?.bundled ? ' · 内置' : ''}
                      </span>
                      {!slot && (
                        <button disabled={busy} className="fh-text" onClick={() => action('pin', p.slot)}>
                          锁定版本
                        </button>
                      )}
                      {slot?.active && !slot.active.bundled && current === p.version && (
                        <button
                          disabled={busy || slot.pinned || expired || (!idle && p.name === 'models')}
                          className="fh-text"
                          onClick={() =>
                            confirm({
                              action: 'install',
                              digest: feed?.digest,
                              id: p.id,
                              title: '校验并修复 ' + labelFor(p.slot),
                            })
                          }
                        >
                          校验并修复
                        </button>
                      )}
                    </div>
                  )
                })}
            </div>
          )}
          {!idle && <small>全部更新和切换模型目录需要先停止模型。</small>}
          {confirmation && (
            <div className="fh-row">
              <b>{confirmation.title}？</b>
              {confirmation.digest && confirmation.digest !== feed?.digest && (
                <small>组件清单已更新，请重新选择。</small>
              )}
              <button className="fh-text" onClick={() => confirm(undefined)}>
                取消
              </button>
              <button
                className="fh-btn"
                disabled={
                  busy ||
                  (!idle && confirmation.action === 'all') ||
                  (confirmation.action !== 'rollback' &&
                    (expired || !confirmation.digest || confirmation.digest !== feed?.digest))
                }
                onClick={() => action(confirmation.action, confirmation.id, confirmation.digest)}
              >
                确认
              </button>
            </div>
          )}
        </>
      )}
      {(failure || readError || s?.error) && <small role="alert">{failure || readError || s?.error}</small>}
    </div>
  )
}
