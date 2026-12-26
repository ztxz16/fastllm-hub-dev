import type { Metrics, StudioState } from './api'
import type { Round } from '../vendor/fastllm-bench/core/metrics.js'
import { makeReport } from '../vendor/fastllm-bench/core/report.js'

export { measure, summarizeBench, workload, type Round } from '../vendor/fastllm-bench/core/metrics.js'
export type { BenchReport } from '../vendor/fastllm-bench/core/report.js'
export { markdown } from '../vendor/fastllm-bench/render/text.js'

export function report(info: StudioState, metrics: Metrics | undefined, rounds: Round[]) {
  const e = info.engine
  const model = info.models.find((m) => m.id === e.id)
  if (e.status !== 'ready' || !model || !e.plan || e.attached || !e.instance)
    throw Error('需要使用 Hub 启动并规划的模型。')
  const hw = metrics?.hardware
  return makeReport(
    {
      model,
      engine: e,
      version: info.version,
      os: info.os,
      ram: hw?.total,
      gpus: (e.gpus?.split(',') ?? []).map((id) => hw?.gpus.find((g) => g.index === id)),
    },
    rounds,
    e.command,
  )
}
