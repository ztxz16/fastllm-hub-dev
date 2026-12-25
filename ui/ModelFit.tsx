import { useEffect, useState } from 'react'
import { Gauge } from 'lucide-react'
import { call, pollVisible, type StudioState, type Metrics } from './api'
import { modelLabel } from './metrics'

export function ModelFit({ info, select }: { info: StudioState; select: (query: string) => void }) {
  const [budget, choose] = useState(0)
  const [expanded, open] = useState(false)
  const [data, set] = useState<Metrics>()
  useEffect(() => {
    return pollVisible(
      (signal) => call('metrics.recent', null, signal),
      (next) => {
        set(next)
        return 3500
      },
      () => set(undefined),
    )
  }, [])
  const gpu = data?.hardware?.gpus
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
  if (info.engine.status !== 'idle') return null
  const seen = data?.hardware && data.at - data.hardware.at < 10000 ? (gpu ?? []) : []
  const available = Math.max(
    0,
    ...seen.map((g) => (g.total != null && g.used != null ? g.total - g.used : 0)),
  )
  const limit = budget * 1024 || available
  const items = info.models.filter((m) => m.size > 0 && !m.local).sort((a, b) => a.size - b.size)
  return (
    <div className="fh-fit">
      <Gauge />
      <div>
        <b>
          {seen
            .map((g) =>
              [
                g.name,
                g.sm && 'SM' + g.sm,
                g.total != null &&
                  g.used != null &&
                  ((g.total - g.used) / 1024).toFixed(1) + ' / ' + (g.total / 1024).toFixed(1) + ' GiB 可用',
              ]
                .filter(Boolean)
                .join(' · '),
            )
            .join('　') || '未读到节点显卡，可手动选择容量估算'}
        </b>
        <button className="fh-text" onClick={() => open(!expanded)} aria-expanded={expanded}>
          {expanded ? '收起' : '我的显卡能跑哪些模型？'}
        </button>
        {expanded && (
          <div className="fh-fit-list">
            <label>
              单卡可用显存　
              <select value={budget} onChange={(e) => choose(+e.target.value)}>
                <option value={0}>自动 · 取空闲最多的一张</option>
                {[8, 11, 12, 16, 20, 24, 32, 48, 64, 72, 80, 96].map((g) => (
                  <option key={g} value={g}>
                    {g} GiB
                  </option>
                ))}
              </select>
            </label>
            {items.map((m) => (
              <div className="fh-row" key={m.id}>
                <button className="fh-text" onClick={() => select(m.name)}>
                  {m.name}
                </button>
                <span>
                  {(m.size / 2 ** 30).toFixed(1)} GiB ·{' '}
                  {!limit ? '待选择容量' : m.size > limit * 2 ** 20 ? '优先评估混推或多卡' : '可评估单卡全载'}
                  {m.status !== 'installed' && info.free_bytes != null && m.size - m.bytes > info.free_bytes
                    ? ' · 磁盘不足'
                    : ''}
                </span>
              </div>
            ))}
            <small>
              仅按下载体积粗筛，未计入 KV 缓存、工作区和格式转换。实际支持取决于
              SM、引擎及主存，请在启动预览中确认。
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
