import { call, type StudioState } from './api'
import { measure, report, workload, type Round } from './bench'

// Keep the job ID until cancellation has reached the node, even if the view closes
// while bench.run is in flight. A later chat must never be cancelled by this job.
export async function runBench(
  info: StudioState,
  total: number,
  signal: AbortSignal,
  step: (n: number) => void,
) {
  const { id, instance } = info.engine
  if (!id || (total > 1 && !instance)) throw Error('无法识别本次启动的模型')
  const rounds: Round[] = []
  async function current() {
    signal.throwIfAborted()
    const state = await call('studio.state', null, signal)
    if (state.engine.status !== 'ready' || state.engine.id !== id || state.engine.instance !== instance)
      throw Error('模型实例已变化，已停止测速')
    signal.throwIfAborted()
    return state
  }
  for (let n = 1; n <= total; n++) {
    step(n)
    await current()
    const job = await call('bench.run', { id, instance })
    let complete = false
    try {
      for (let i = 0; i < 600; i++) {
        signal.throwIfAborted()
        await new Promise((resolve) => setTimeout(resolve, 350))
        signal.throwIfAborted()
        const reply = await call('chat.read', job, signal)
        if (!reply.done) continue
        complete = true
        if (reply.error) throw Error(reply.error)
        if (reply.finish === 'cancelled') throw Error('测试已取消')
        if (total > 1) rounds.push(measure(reply))
        break
      }
      if (!complete) throw Error('测试超时')
    } finally {
      if (!complete) await call('chat.cancel', job).catch(() => {})
    }
  }
  if (total === workload.rounds) {
    const hw = await call('metrics.recent', null, signal)
    return report(await current(), hw, rounds)
  }
}
