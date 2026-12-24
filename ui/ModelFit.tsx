import { useEffect, useState } from 'react'
import { Gauge } from 'lucide-react'
import { call, type StudioState, type Metrics } from './api'
import { modelLabel } from './metrics'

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
            · 切换模型时会重新评估可回收显存。
          </small>
        </div>
      </div>
    )
  if (info.engine.status !== 'idle' || !gpu?.length || !data?.hardware || data.at - data.hardware.at > 10000)
    return null
  return (
    <div className="fh-fit">
      <Gauge />
      <div>
        <b>
          {gpu
            .map(
              (g) =>
                'GPU ' +
                g.index +
                ' · ' +
                (g.total == null || g.used == null
                  ? '未上报显存'
                  : ((g.total - g.used) / 1024).toFixed(1) + ' GiB 空闲'),
            )
            .join('　')}
        </b>
        <small>选择已安装模型的「启动模型」，可预览引擎计算的权重、KV 缓存和工作区预算。</small>
      </div>
    </div>
  )
}
