import { useState } from 'react'
import { Check, Copy, Download, FileDiff, X } from 'lucide-react'
import { type Patch } from './agentThreads'

export function Counts({ patches }: { patches: Patch[] }) {
  return (
    <span className="ag-totals">
      <b>+{patches.reduce((n, f) => n + f.plus, 0)}</b>
      <b>−{patches.reduce((n, f) => n + f.minus, 0)}</b>
    </span>
  )
}

export function AgentReview({ patches, close }: { patches: Patch[]; close: () => void }) {
  const [copied, set] = useState('')
  const raw = patches.map((f) => f.raw).join('')
  function download() {
    const a = document.createElement('a')
    a.href = URL.createObjectURL(new Blob([raw], { type: 'text/plain' }))
    a.download = 'changes.patch'
    a.click()
    setTimeout(() => URL.revokeObjectURL(a.href), 1000)
  }
  return (
    <div className="ag-info ag-review">
      <div className="ag-line">
        <h2>审阅补丁</h2>
        <button className="fh-icon" aria-label="关闭审阅" onClick={close}>
          <X />
        </button>
      </div>
      <div className="ag-line">
        <small>{patches.length} 个文件 · 尚未应用</small>
        <Counts patches={patches} />
      </div>
      {patches.map((p, i) => (
        <details key={p.name + i} open>
          <summary>
            <FileDiff />
            {p.name}
            <Counts patches={[p]} />
          </summary>
          <pre>
            {p.raw
              .split('\n')
              .slice(2, -1)
              .map((line, i) => (
                <span
                  key={i}
                  className={
                    line.startsWith('+')
                      ? 'ag-ins'
                      : line.startsWith('-')
                        ? 'ag-del'
                        : line.startsWith('@@')
                          ? 'ag-hunk'
                          : ''
                  }
                >
                  {line + '\n'}
                </span>
              ))}
          </pre>
        </details>
      ))}
      <div className="ag-line">
        <button
          className="fh-btn"
          onClick={async () => {
            try {
              await navigator.clipboard.writeText(raw)
              set('已复制')
            } catch {
              set('请手动复制')
            }
            setTimeout(() => set(''), 1500)
          }}
        >
          {copied ? <Check /> : <Copy />}
          {copied || '复制补丁'}
        </button>
        <button className="fh-btn primary" onClick={download}>
          <Download />
          下载补丁
        </button>
      </div>
      <p>这是模型生成的修改建议，请核对文件名和内容后再使用。</p>
    </div>
  )
}
