import { useEffect, useRef, useState } from 'react'
import type { Entry } from '../vendor/fastllm-bench/core/catalog.js'
import type { BenchReport } from './bench'
import type { StudioState } from './api'

export type Replay = {
  token: string
  entry: Entry
  phase: 'waiting' | 'running' | 'done' | 'failed'
  round?: number
  card?: BenchReport
  error?: string
}
export function useReplay(info: StudioState | undefined, online: boolean) {
  const [task, set] = useState<Replay>()
  const active = useRef<AbortController | undefined>(undefined)
  function cancel() {
    active.current?.abort()
    active.current = undefined
    set(undefined)
  }
  function schedule(entry: Entry, token: string) {
    cancel()
    set({ token, entry, phase: 'waiting' })
  }
  useEffect(() => () => active.current?.abort(), [])
  useEffect(() => {
    if (!task || !info || !online || task.phase !== 'waiting' || active.current) return
    const { setup, engine } = info
    const fail = (error: string) => set({ ...task, phase: 'failed', error })
    if (setup) {
      if (setup.token !== task.token || setup.stage === 'failed') fail('启动任务已变化或失败，未执行测速。')
      return
    }
    if (engine.status === 'loading' && engine.id === task.entry.s.id) return
    if (
      engine.status !== 'ready' ||
      engine.setup_token !== task.token ||
      engine.id !== task.entry.s.id ||
      !engine.instance ||
      engine.attached
    ) {
      fail('本次启动已取消或模型实例不匹配，未执行测速。')
      return
    }
    const controller = new AbortController()
    const { signal } = controller
    active.current = controller
    const progress = (round: number) => {
      if (!signal.aborted) set({ ...task, phase: 'running', round })
    }
    progress(1)
    void (async () => {
      try {
        const [{ runBench }, { workload }] = await Promise.all([import('./runBench'), import('./bench')])
        const card = await runBench(info, workload.rounds, signal, progress)
        if (!signal.aborted) set({ ...task, phase: 'done', card })
      } catch (e) {
        if (!signal.aborted) fail(String(e).replace(/^Error: /, ''))
      } finally {
        if (active.current === controller) active.current = undefined
      }
    })()
  }, [task, info, online])
  return {
    task,
    cancel,
    schedule,
    running: task?.phase === 'running',
    pending: task?.phase === 'waiting' || task?.phase === 'running',
  }
}
