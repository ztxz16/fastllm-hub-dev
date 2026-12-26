import { useEffect, useState, useRef } from 'react'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { Download, Copy, Languages } from 'lucide-react'
import { markdown, type BenchReport } from './bench'
import { draw, qrNotice } from '../vendor/fastllm-bench/render/canvas.js'

export function BenchCard({ value, close }: { value: BenchReport; close: () => void }) {
  const [en, english] = useState(false),
    [msg, note] = useState('')
  const canvas = useRef<HTMLCanvasElement>(null)
  const code = useRef<HTMLInputElement>(null)
  async function copyCode() {
    if (!code.current) return
    code.current.select()
    try {
      await navigator.clipboard.writeText(code.current.value)
      note('已复制配置码 · 在模型库选择「导入分享码」')
    } catch {
      note('已选中配置码，请手动复制')
    }
  }
  useEffect(() => {
    draw(canvas.current!, value, en)
    note('')
  }, [value, en])
  async function save(kind: 'png' | 'json' | 'md') {
    try {
      const md = markdown(value, en)
      if (kind === 'md' && navigator.clipboard) {
        try {
          await navigator.clipboard.writeText(md)
          note('已复制 Markdown')
          return
        } catch {
          /* Download instead if clipboard is unavailable. */
        }
      }
      const blob =
        kind === 'png'
          ? await new Promise<Blob>((ok, fail) =>
              canvas.current!.toBlob((b) => (b ? ok(b) : fail(Error('无法编码 PNG')))),
            )
          : new Blob([kind === 'md' ? md : JSON.stringify(value, null, 2)], {
              type: kind === 'md' ? 'text/markdown' : 'application/json',
            })
      if (isTauri()) {
        const name = await invoke<string>('save_benchmark', {
          extension: kind,
          data: Array.from(new Uint8Array(await blob.arrayBuffer())),
        })
        note('已保存到下载目录 · ' + name)
      } else {
        const a = document.createElement('a')
        a.download = 'fastllm-' + value.date + (kind === 'png' ? (en ? '-en' : '-zh') : '') + '.' + kind
        a.href = URL.createObjectURL(blob)
        a.click()
        setTimeout(() => URL.revokeObjectURL(a.href), 5000)
        note('已生成 ' + a.download)
      }
    } catch (e) {
      note(String(e))
    }
  }
  return (
    <section className="db-share">
      <div className="db-sharebar">
        <b>测速报告</b>
        <button className="fh-text" onClick={() => english(!en)}>
          <Languages />
          {en ? '中文' : 'English'}
        </button>
        <button className="fh-btn" onClick={() => save('png')}>
          <Download />
          导出速度图
        </button>
        <button className="fh-btn" onClick={() => save('md')}>
          <Copy />
          复制战报
        </button>
        <button className="fh-btn" onClick={() => save('json')}>
          导出 JSON
        </button>
        <button className="fh-text" onClick={close}>
          关闭
        </button>
      </div>
      <canvas ref={canvas} role="img" aria-label={markdown(value, en)} />
      {value.share_code && (
        <div className="db-sharebar">
          <input
            ref={code}
            aria-label="配置码"
            readOnly
            value={value.share_code}
            onClick={(e) => e.currentTarget.select()}
          />
          <button className="fh-btn" onClick={copyCode}>
            <Copy />
            复制配置码
          </button>
        </div>
      )}
      <small>仅本地生成，包含硬件与运行参数，已排除路径、对话、密钥和设备编号。分享前请核对配置。</small>
      {value.command && (
        <details>
          <summary>查看复现命令与逐轮数据</summary>
          <pre>{markdown(value, en)}</pre>
        </details>
      )}
      <small role="status">{msg}</small>
      <details>
        <summary>二维码组件许可</summary>
        <pre>{qrNotice}</pre>
      </details>
    </section>
  )
}
