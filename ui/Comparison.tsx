import type { Replay } from './useReplay'
import { compare } from '../vendor/fastllm-bench/core/community.js'
import { BenchCard } from './BenchCard'
export function Comparison({ task, close }: { task: Replay; close: () => void }) {
  const { entry, card } = task
  if (!card) return null
  let result: ReturnType<typeof compare> | undefined
  try {
    result = compare(entry, card)
  } catch {
    /* Preserve the local report when hardware telemetry is incomplete. */
  }
  return (
    <>
      <section className="db-comparison">
        <div className="db-sharebar">
          <b>
            复现对比 · {entry.name} · {entry.quant}
          </b>
          <button className="fh-text" onClick={close}>
            关闭对比
          </button>
        </div>
        <div>
          {entry.origin === 'local' ? '本地参考' : '社区参考'} · {entry.gpu} · {entry.samples.length} 次实测 ·{' '}
          {entry.date}
        </div>
        {result ? (
          <>
            <div>
              本次 · {result.actual.gpu} · {result.actual.detail}
            </div>
            <table>
              <thead>
                <tr>
                  <th>指标</th>
                  <th>参考</th>
                  <th>本次</th>
                  <th>变化</th>
                </tr>
              </thead>
              <tbody>
                {result.metrics.map(({ title, unit, value, base, delta, lower }) => {
                  const digits = unit === 'ms' ? 2 : 1
                  const pct = unit === '%'
                  const diff = pct && value != null && base != null ? value - base : delta
                  return (
                    <tr key={title}>
                      <th>
                        {title} <small>{unit}</small>
                      </th>
                      <td>{base?.toFixed(digits) ?? '—'}</td>
                      <td>{value?.toFixed(digits) ?? '—'}</td>
                      <td className={diff != null && (lower ? diff < 0 : diff > 0) ? 'better' : ''}>
                        {diff === null
                          ? '—'
                          : (diff > 0 ? '+' : '') + diff.toFixed(1) + (pct ? ' 个百分点' : '%')}
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
            <small>
              首字延迟越低越好。
              {result.notes.length > 0
                ? '以下差异会影响比较，数据仅供参考。' + result.notes.join('、') + '。'
                : ''}
            </small>
          </>
        ) : (
          <small>本次报告缺少可验证的硬件或启动参数，无法计算对比。</small>
        )}
      </section>
      <BenchCard value={card} close={close} />
    </>
  )
}
