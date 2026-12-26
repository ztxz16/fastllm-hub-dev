import { useEffect, useRef, useState } from 'react'
import { Gauge } from 'lucide-react'
import {
  call,
  pollVisible,
  type StudioState,
  type Metrics,
  type Fit,
  type Advice,
  type LocalModel,
} from './api'
import { modelLabel } from './metrics'
import { insufficientSpace } from './Downloads'

export function useAdvice(info: StudioState | undefined, enabled: boolean) {
  const [advice, set] = useState<Advice>()
  const [refresh, update] = useState(0)
  const requested = useRef(0)
  const key =
    info?.guided && enabled && info.engine.status === 'idle' && (!info.setup || info.setup.stage === 'failed')
      ? info.models.map((m) => [m.id, m.revision, m.local, m.supported, m.file, m.size].join('|')).join('/')
      : ''
  useEffect(() => {
    set(undefined)
    if (!key) return
    return pollVisible(
      (signal) => {
        const force = requested.current !== refresh
        requested.current = refresh
        return call(force ? 'model.recheck' : 'model.advice', null, signal)
      },
      (v) => {
        if (v.checking) return 480
        set(v)
        return 121000
      },
      (e) => {
        set({ error: String(e) })
        return false
      },
    )
  }, [key, refresh])
  return { advice: key ? advice : undefined, refreshAdvice: () => update((n) => n + 1) }
}
export function priority(info: StudioState, m: LocalModel, advice?: Advice) {
  if (m.status === 'invalid' || insufficientSpace(info, m)) return 6
  const fit = advice?.models?.[m.id]
  if (!fit) return 4
  return { gpu: 0, hybrid: 1, review: 2, blocked: 5 }[fit.level]
}
export const gib = (n: number) => (n / 1024).toFixed(1) + ' GiB'
export function explanation(fit: Fit) {
  return (
    fit.reason + (fit.host_mib && fit.level !== 'blocked' ? ' · 建议可用主存约 ' + gib(fit.host_mib) : '')
  )
}
export function nodeLabel(a?: Advice) {
  if (!a) return '正在检查显卡、内存和引擎版本…'
  if (a.error) return a.error
  return (
    a.gpus?.map((g) => g.name + ' · SM' + g.sm + ' · 可用预算 ' + gib(g.available)).join(' / ') +
    ' · 主存预算 ' +
    gib(a.host_mib ?? 0)
  )
}
export function ModelFit({
  info,
  select,
  advice,
  refresh,
}: {
  info: StudioState
  select: (query: string) => void
  advice?: Advice
  refresh: () => void
}) {
  const [budget, choose] = useState(0)
  const [expanded, open] = useState(false)
  const [data, set] = useState<Metrics>()
  useEffect(() => {
    if (info.engine.status !== 'ready') return
    return pollVisible(
      (signal) => call('metrics.recent', null, signal),
      (next) => {
        set(next)
        return 3500
      },
      () => set(undefined),
    )
  }, [info.engine.status])
  const active = info.engine.status === 'ready' ? info.models.find((m) => m.id === info.engine.id) : null
  const observed = data?.samples
    .filter(
      (s) =>
        s.model === active?.id &&
        s.context === info.engine.context &&
        s.source === 'benchmark' &&
        s.status === 200 &&
        s.decode_us &&
        s.tokens > 1,
    )
    .at(-1)
  if (active)
    return (
      <div className="fh-fit">
        <Gauge />
        <div>
          <b>{modelLabel(active)} 已在当前设备运行</b>
          <small>
            上下文 {info.engine.context?.toLocaleString()} tokens
            {observed
              ? ' · 最近一次测试 Decode ' +
                (((observed.tokens - 1) * 1e6) / observed.decode_us).toFixed(1) +
                ' tok/s'
              : ''}{' '}
            · 切换模型时会重新评估可回收显存。
          </small>
        </div>
      </div>
    )
  if (info.engine.status !== 'idle' || (info.setup && info.setup.stage !== 'failed')) return null
  if (!info.guided) return null
  return (
    <div className="fh-fit">
      <Gauge />
      <div>
        <b>{nodeLabel(advice)}</b>
        <div className="fit-links">
          <button className="fh-text" onClick={() => open(!expanded)} aria-expanded={expanded}>
            {expanded ? '收起' : '我的显卡能跑哪些模型？'}
          </button>
          {advice && (
            <button className="fh-text" onClick={refresh}>
              重新检查
            </button>
          )}
        </div>
        {expanded && (
          <div className="fh-fit-list">
            <label>
              单卡可用显存　
              <select value={budget} onChange={(e) => choose(+e.target.value)}>
                <option value={0}>自动 · 当前节点</option>
                {Object.keys(Object.values(advice?.simulations ?? {})[0] ?? {}).map((g) => (
                  <option key={g} value={g}>
                    {g} GiB
                  </option>
                ))}
              </select>
            </label>
            {info.models.map((m) => {
              const f = budget ? advice?.simulations?.[m.id]?.[budget] : advice?.models?.[m.id]
              return (
                <div className="fh-row" key={m.id}>
                  <button className="fh-text" onClick={() => select(m.name)}>
                    {m.name}
                  </button>
                  <span>
                    {f ? explanation(f) : '待检查'}
                    {!budget && insufficientSpace(info, m) ? ' · 磁盘不足' : ''}
                  </span>
                </div>
              )
            })}
            <small>
              {budget
                ? '仅模拟单卡显存预算，假设主存充足，不代表当前系统或驱动支持。'
                : '自动检查使用当前节点和可用发布包。'}
              按标准权重布局估算，映射表可按需读取。上下文、草稿、实际分片和工作区以启动规划为准。
            </small>
            <button className="fh-text" onClick={() => select('')}>
              显示全部模型
            </button>
          </div>
        )}
      </div>
    </div>
  )
}
