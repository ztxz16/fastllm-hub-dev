import { useEffect, useRef, useState } from 'react'
import { call, pollVisible, type Advice, type StudioState } from './api'
import { fmt, insufficientSpace, left } from './Downloads'
import { checkShared } from './ShareImport'
import { readCatalog, type Entry, type GPU } from '../vendor/fastllm-bench/core/catalog.js'
import { mountLibrary } from '../vendor/fastllm-bench/render/library.js'
import '../vendor/fastllm-bench/render/library.css'
import index from '../vendor/fastllm-bench/catalog.json'

const catalog = readCatalog(index, false)

function availability(info: StudioState, advice: Advice | undefined, e: Entry) {
  const { s, m, installed, draft, needsDraft, issues, ready } = checkShared(e.s, info, advice)
  if (!m || !s) return { issue: '节点没有匹配的模型或量化格式' }
  if (!ready) return { issue: issues[0] ?? '等待节点预检' }
  if (insufficientSpace(info, m) || (needsDraft && draft && insufficientSpace(info, draft)))
    return { issue: '存储空间不足，请检查下载位置' }
  const bytes = (installed ? 0 : left(m)) + (needsDraft && draft ? left(draft) : 0)
  return {
    note:
      (bytes ? '权重还需下载 ' + fmt(bytes) : '已有权重可复用') +
      (s !== e.s ? ' · 按本机容量估算' : '') +
      ' · 启动前复核',
  }
}

export default function Community({
  info,
  advice,
  useCode,
}: {
  info: StudioState
  advice?: Advice
  useCode: (code: string) => void
}) {
  const host = useRef<HTMLDivElement>(null)
  const view = useRef<ReturnType<typeof mountLibrary> | undefined>(undefined)
  const latest = useRef({ info, advice, useCode })
  latest.current = { info, advice, useCode }
  const [fallback, setFallback] = useState<GPU[]>([])
  const key = JSON.stringify([
    info.engine.status,
    info.setup?.stage,
    info.free_bytes,
    info.locations,
    info.models.map((m) => [m.id, m.status, m.revision, m.supported, m.bytes, m.reuse?.bytes]),
    info.drafts?.map((d) => [d.id, d.status, d.bytes]),
  ])
  useEffect(() => {
    const instance = mountLibrary(host.current!, catalog, { use: (code) => latest.current.useCode(code) })
    view.current = instance
    return () => {
      instance.destroy()
      view.current = undefined
    }
  }, [])
  useEffect(() => {
    const show = (gpus: GPU[]) =>
      view.current?.hardware(gpus, (e) => availability(latest.current.info, latest.current.advice, e))
    const gpus = advice?.gpus
    if (gpus?.length && gpus.every((g) => g.total)) {
      show(gpus.map((g) => ({ name: g.name, sm: g.sm, mib: g.total! })))
      return
    }
    show(fallback)
  }, [key, advice, fallback])
  useEffect(() => {
    if (advice?.gpus?.length && advice.gpus.every((g) => g.total)) return
    // An active node may have no setup advice. Read its own hardware, never the browser's.
    let attempts = 0
    return pollVisible(
      (signal) => call('metrics.recent', null, signal),
      (m) => {
        const rows = m.hardware?.gpus
        if (!rows?.length && ++attempts < 3) return 700
        if (rows?.length && rows.every((g) => g.total && g.sm))
          setFallback(rows.map((g) => ({ name: g.name, sm: g.sm!, mib: g.total! })))
        return
      },
      () => false,
    )
  }, [advice, info.engine.status])
  return <div className="fh-community" ref={host} />
}
