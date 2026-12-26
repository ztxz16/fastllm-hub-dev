import { useEffect, useState } from 'react'
import { CircleAlert, CircleCheck, CircleX, Download, RefreshCcw } from 'lucide-react'
import { call, pollVisible, type Diagnostic, type LocalModel } from './api'
import { saveReport } from './saveReport'

const levels = {
  ok: { icon: CircleCheck, label: '通过' },
  warning: { icon: CircleAlert, label: '需关注' },
  error: { icon: CircleX, label: '需处理' },
}

export default function Doctor({ models, initial }: { models: LocalModel[]; initial?: string }) {
  const [id, select] = useState(() => models.find((m) => m.id === initial)?.id ?? '')
  const [round, refresh] = useState(0)
  const [report, show] = useState<Diagnostic>()
  const [error, fail] = useState('')
  const [message, note] = useState('')
  const busy = !report && !error
  function check(model: string) {
    show(undefined)
    fail('')
    note('')
    select(model)
    refresh((n) => n + 1)
  }
  useEffect(
    () =>
      pollVisible(
        (signal) => call('node.doctor', id ? { id } : null, signal),
        (value) => {
          if ('checking' in value) return 350
          show(value)
        },
        (err) => {
          fail(String(err))
          return false
        },
      ),
    [id, round],
  )
  async function save(value: Diagnostic) {
    try {
      const data = new Blob([JSON.stringify(value, null, 2)], { type: 'application/json' })
      note(await saveReport(data, 'json', 'doctor-' + value.timestamp))
    } catch (e) {
      note(String(e))
    }
  }
  return (
    <section className="fh-doctor" aria-busy={busy}>
      <select aria-label="诊断范围" value={id} disabled={busy} onChange={(e) => check(e.target.value)}>
        <option value="">当前节点 · 已安装的引擎</option>
        {models.map((m) => (
          <option key={m.id} value={m.id}>
            {m.name.includes(m.quant) ? m.name : m.name + ' · ' + m.quant}
          </option>
        ))}
      </select>
      {busy && <div role="status">正在检查节点资源和引擎依赖…</div>}
      {error && (
        <div role="alert" data-level="error">
          {error}
        </div>
      )}
      {report && (
        <>
          <div className="fh-doctor-summary">
            <strong data-level={report.status}>
              {levels[report.status].label} · {report.checks.filter((c) => c.level === 'ok').length} /{' '}
              {report.checks.length} 项通过
            </strong>
            <small>
              Hub {report.version} · {report.os} / {report.arch}
            </small>
          </div>
          <ul>
            {report.checks.map((c, i) => {
              const { icon: Icon, label } = levels[c.level]
              return (
                <li key={i}>
                  <Icon data-level={c.level} aria-label={label} />
                  <div>
                    <b>{c.title}</b>
                    <span>{c.detail}</span>
                  </div>
                </li>
              )
            })}
          </ul>
        </>
      )}
      <small>仅检查当前节点，不下载或加载权重。报告已排除路径、对话、密钥和原始日志。</small>
      <footer>
        <button className="fh-btn" disabled={busy} onClick={() => check(id)}>
          <RefreshCcw />
          重新检查
        </button>
        {report && (
          <button className="fh-btn primary" onClick={() => save(report)}>
            <Download />
            导出诊断报告
          </button>
        )}
      </footer>
      {message && <small role="status">{message}</small>}
    </section>
  )
}
