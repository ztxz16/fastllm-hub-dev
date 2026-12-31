import { useEffect, useRef, useState } from 'react'
import { call, pollVisible, type Advice, type StudioState } from './api'
import { fmt, insufficientSpace, left } from './Downloads'
import { checkShared } from './ShareImport'
import { readCatalog, type Entry, type GPU } from '../vendor/fastllm-bench/core/catalog.js'
import { mountLibrary } from '../vendor/fastllm-bench/render/library.js'
import { cached, refresh } from '../vendor/fastllm-bench/core/online.js'
import type { Snapshot } from '../vendor/fastllm-bench/core/community.js'
import '../vendor/fastllm-bench/render/library.css'
import index from '../vendor/fastllm-bench/catalog.json'

const catalog = readCatalog(index, false)

function availability(info: StudioState, advice: Advice | undefined, e: Entry) {
  const { s, m, installed, draft, needsDraft, issues, ready } = checkShared(e.s, info, advice)
  if (!m || !s) return { issue: '未找到匹配的模型或量化格式' }
  if (!ready) return { issue: issues[0] ?? '等待环境检查' }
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
  useCode: (entry: Entry) => void
}) {
  const host = useRef<HTMLDivElement>(null)
  const [feed, setFeed] = useState<Snapshot>()
  const [message, note] = useState('')
  const [checking, setChecking] = useState(true)
  const controller = useRef<AbortController | undefined>(undefined)
  function apply(next: Snapshot) {
    view.current?.update(next.data)
    setFeed(next)
  }
  async function update() {
    if (checking) return
    setChecking(true)
    note('')
    const cancel = new AbortController()
    controller.current = cancel
    const timeout = setTimeout(() => cancel.abort(), 15000)
    try {
      const { snapshot, changed } = await refresh(cancel.signal)
      if (!changed && feed?.serial === snapshot.serial) note('已是最新版本')
      else {
        apply(snapshot)
        note('签名已验证，已更新配置库')
      }
    } catch (e) {
      note(
        '更新失败，继续使用当前库。' +
          (cancel.signal.aborted ? '连接超时' : e instanceof TypeError ? '请检查网络后重试。' : String(e).replace(/^Error: /, '')),
      )
    } finally {
      clearTimeout(timeout)
      setChecking(false)
    }
  }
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
    const instance = mountLibrary(host.current!, catalog, {
      use: (_, entry) => latest.current.useCode(entry),
    })
    view.current = instance
    let live = true
    cached()
      .then((next) => {
        if (live && next) apply(next)
      })
      .catch(() => {
        if (live) note('本地快照无法验证，已使用随包配置库。')
      })
      .finally(() => {
        if (live) setChecking(false)
      })
    return () => {
      live = false
      controller.current?.abort()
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
  return (
    <div className="fh-community">
      <div className="fh-feed-version">
        <span>
          {feed ? '已签名 · 第 ' + feed.serial + ' 版 · ' + feed.published.slice(0, 10) : '随包配置库'} ·{' '}
          {(feed?.data ?? catalog).runs.length} 条记录
        </span>
        <button
          className="fh-btn"
          title="从 fastllm.com.cn 获取签名配置库，不上传报告"
          disabled={checking}
          onClick={update}
        >
          {checking ? '正在检查…' : '检查更新'}
        </button>
        <small role="status">{message}</small>
      </div>
      <div ref={host} />
    </div>
  )
}
