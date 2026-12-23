import { useEffect, useState } from 'react'
import { Gauge } from 'lucide-react'
import { call, type StudioState, type Metrics } from './api'
import { modelLabel, recommend } from './metrics'

export function ModelFit({ info }: { info: StudioState }) {
  const [data, set] = useState<Metrics>()
  useEffect(() => {
    let live = true,
      timer: ReturnType<typeof setTimeout>
    async function poll() {
      try {
        const next = await call('metrics.recent', null)
        if (live) set(next)
      } catch {
        if (live) set(undefined)
      }
      if (live) timer = setTimeout(poll, 3500)
    }
    void poll()
    return () => {
      live = false
      clearTimeout(timer)
    }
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
            · 当前显存已包含模型，停止后可重新评估。
          </small>
        </div>
      </div>
    )
  if (
    !info.runtime ||
    info.engine.status !== 'idle' ||
    !gpu ||
    gpu.length !== 1 ||
    !data?.hardware ||
    data.at - data.hardware.at > 10000
  )
    return null
  const pick = recommend(
    info.models.filter((m) => m.engine === 'fastq4'),
    gpu[0],
  )
  if (!pick) return null
  return (
    <div className="fh-fit">
      <Gauge />
      <div>
        <b>{pick.model ? '建议先试 ' + pick.model.quant : '未找到有足够显存余量的候选'}</b>
        <small>
          GPU {gpu[0].index} 可用 {pick.free.toFixed(1)} GiB。仅对 fastq4
          按权重文件大小估算，优先已安装且占用较小的模型。实际开销取决于上下文、KV 和工作区。
        </small>
      </div>
    </div>
  )
}
