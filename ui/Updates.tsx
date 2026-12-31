import { useState, useEffect } from 'react'
import { call, pollVisible, type EngineBuild, type ReleaseAction, type ReleaseState } from './api'
import { compareVersions } from './share'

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
  const [confirmation, confirm] = useState<{ action: ReleaseAction; id: string; title: string }>()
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
  async function action(action: ReleaseAction, id?: string) {
    confirm(undefined)
    wait(true)
    error('')
    if (action === 'check') list(undefined)
    try {
      set(await call('release.run', { action, id }))
    } catch (e) {
      error(String(e))
    } finally {
      wait(false)
    }
  }
  const busy = pending || s?.busy
  const slots = s?.slots.filter((v) => !target || v.name === target.engine) ?? []
  const installed = slots[0]?.active?.version
  const expired = !!s?.expires && s.expires * 1000 <= Date.now()
  const available = feed?.available?.filter(
    (p) =>
      !target ||
      (p.kind === 'engine' &&
        p.name === target.engine &&
        compareVersions(p.version, target.version) === 1 &&
        (!installed || compareVersions(p.version, installed) === 1)),
  )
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
            <small>Linux 绿色包自动选择显卡架构。退出 Hub 后将新版解压到新目录。请保留原目录中的 Agent 数据。</small>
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
              <a
                href="https://www.modelscope.cn/models/huangyuyang/fastllm-hub/files"
                target="_blank"
                rel="noreferrer"
              >
                ModelScope 镜像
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
          {!idle && <small>可以检查版本，停止模型后可安装和回滚。</small>}
          {slots.map((v) => (
            <div className="fh-row" key={v.name}>
              <span>
                {v.name}　v{v.active?.version}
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
                    disabled={busy || !idle || v.pinned}
                    onClick={() =>
                      confirm({
                        id: v.name,
                        action: 'rollback',
                        title: '回滚 ' + v.name + ' → ' + v.previous?.version,
                      })
                    }
                  >
                    回滚到 {v.previous.version}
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
            const cur = s.slots.find((r) => r.name === p.name)
            const current = cur?.active?.id === p.id && cur.active.version === p.version
            const label = target ? '升级' : current ? '校验并修复' : '安装'
            const matches =
              target && p.version === target.requested.version && p.source === target.requested.source
            return (
              <div className="fh-row" key={p.id}>
                <span>
                  {p.name === 'models' ? '模型目录' : p.name}　v{p.version}
                  {p.sm ? ' · SM' + p.sm : ''} · {(p.bytes / 1048576).toFixed(2)} MiB
                  {target && p.source && ' · ' + p.source.slice(0, 10)}
                  {target && <small>{matches ? '与分享引擎一致' : '与分享引擎不同，升级后需重新检查'}</small>}
                  {!!p.runtime?.length && <small>随引擎安装　{p.runtime.join('、')}</small>}
                  {!!p.libraries?.length && <small>系统依赖　{p.libraries.join('、')}</small>}
                </span>
                <button
                  className="fh-btn"
                  disabled={busy || !idle || cur?.pinned || expired}
                  onClick={() =>
                    confirm({ action: 'install', id: p.id, title: label + ' ' + p.id + ' v' + p.version })
                  }
                >
                  {label}
                </button>
              </div>
            )
          })}
          {target && !busy && !expired && available?.length === 0 && !s.error && s.result?.available && (
            <small role="status">当前频道没有适合本机的更新版 {target.engine}。</small>
          )}
          {!target && feed?.available && (
            <small>
              清单中共 {feed.available.length}{' '}
              个兼容组件。更新模型目录不会下载权重。官方便携包请退出后从原入口重新启动 Hub。独立工具可用
              fastllm-hub update exec 运行选定版本。
            </small>
          )}
          {confirmation && (
            <div className="fh-row">
              <b>{confirmation.title}？</b>
              <button className="fh-text" onClick={() => confirm(undefined)}>
                取消
              </button>
              <button
                className="fh-btn"
                disabled={busy || !idle || (confirmation.action === 'install' && expired)}
                onClick={() => action(confirmation.action, confirmation.id)}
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
