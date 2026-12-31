import { useEffect, useState, useRef } from 'react'
import { parseShare, shareBase } from './share'
import scanLicense from 'jsqr/LICENSE?raw'
import { saveReport } from './saveReport'
import { Download, Copy, Languages } from 'lucide-react'
import { markdown, type BenchReport } from './bench'
import accelerator from '../vendor/fastllm-bench/render/accelerator.webp'
import { draw, qrNotice, loadArtwork } from '../vendor/fastllm-bench/render/canvas.js'
import { submission } from '../vendor/fastllm-bench/core/community.js'
import { contribute } from '../vendor/fastllm-bench/core/online.js'

function Contribution({ value }: { value: BenchReport }) {
  const [pending, wait] = useState(false)
  const [submitted, done] = useState('')
  const [error, fail] = useState('')
  const [confirm, accept] = useState(false)
  const cancel = useRef<AbortController | undefined>(undefined)
  useEffect(() => () => cancel.current?.abort(), [])
  let data: ReturnType<typeof submission>
  try {
    const { build: _build, ...communityReport } = value
    data = submission(communityReport)
  } catch {
    return <small>报告未记录完整的配置码、量化或物理显卡，无法投稿。</small>
  }
  async function send() {
    if (!confirm || pending) return
    const controller = new AbortController()
    cancel.current = controller
    const timer = setTimeout(() => controller.abort(), 15000)
    wait(true)
    fail('')
    try {
      const receipt = await contribute(data, controller.signal)
      done(
        { pending: '等待审核', approved: '已通过审核', rejected: '审核未通过' }[receipt.status] +
          ' · ' +
          receipt.id,
      )
    } catch (e) {
      fail('未收到有效回执，可稍后重试。' + String(e).replace(/^Error: /, ''))
    } finally {
      clearTimeout(timer)
      wait(false)
    }
  }
  return (
    <details className="db-contribute">
      <summary>投稿到社区配置库</summary>
      <p>发送至 fastllm.com.cn，审核通过后可公开展示。下方为完整投稿内容。不会发送会话、命令或文件路径。</p>
      <pre>{JSON.stringify(data, null, 2)}</pre>
      {submitted ? (
        <strong role="status">{submitted}</strong>
      ) : (
        <>
          <label>
            <input
              type="checkbox"
              checked={confirm}
              disabled={pending}
              onChange={(e) => accept(e.target.checked)}
            />
            我已核对以上数据，确认来自真实硬件并同意公开
          </label>
          <button className="fh-btn primary" disabled={!confirm || pending} onClick={send}>
            {pending ? '提交中…' : '确认投稿'}
          </button>
          {error && <div role="alert">{error}</div>}
        </>
      )}
    </details>
  )
}

export function BenchCard({ value, close }: { value: BenchReport; close: () => void }) {
  const [en, english] = useState(false),
    [msg, note] = useState('')
  const [link, setLink] = useState(true)
  const [artwork, setArtwork] = useState<HTMLImageElement | null>()
  useEffect(() => {
    let current = true
    loadArtwork(accelerator).then((image) => {
      if (current) setArtwork(image)
    })
    return () => {
      current = false
    }
  }, [])
  const canLink = !!value.share_code && !!parseShare(shareBase + value.share_code)
  const canvas = useRef<HTMLCanvasElement>(null)
  const code = useRef<HTMLInputElement>(null)
  async function copyCode() {
    if (!code.current) return
    code.current.select()
    try {
      await navigator.clipboard.writeText(code.current.value)
      note('已复制配置码 · 模型库 → 导入配置码')
    } catch {
      note('已选中配置码，请手动复制')
    }
  }
  useEffect(() => {
    draw(canvas.current!, value, en, link && canLink, artwork)
    note('')
  }, [value, en, link, canLink, artwork])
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
      const suffix = kind === 'png' ? (en ? '-en' : '-zh') : ''
      note(await saveReport(blob, kind, value.date + suffix))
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
        <button className="fh-btn" disabled={artwork === undefined} onClick={() => save('png')}>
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
      {canLink && (
        <div className="db-sharebar">
          <label>
            <input type="checkbox" checked={link} onChange={(e) => setLink(e.target.checked)} />
            扫码打开安装引导
          </label>
          <small>
            {link
              ? '手机扫码可查看配置和安装指引。电脑上也可直接把图片粘贴到模型库。'
              : '扫码只显示配置码，不打开官网。两种速度图都可在 Hub 离线导入。'}
          </small>
        </div>
      )}
      <canvas ref={canvas} role="img" aria-label={markdown(value, en)} />
      {value.build && (
        <small>
          引擎{' '}
          {value.build.engine
            ? value.build.engine.version + ' · ' + value.build.engine.source.slice(0, 8)
            : '版本未知'}
          {' / '}权重 {value.build.model_revision?.slice(0, 8) ?? '版本未知'}
          {value.build.draft_revision && ' / 草稿 ' + value.build.draft_revision.slice(0, 8)}
        </small>
      )}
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
      <small>
        {value.share_code && '收到速度图后，可在模型库首页直接粘贴图片。'}
        图片在本机生成，含硬件与运行参数，不含路径、对话、密钥或设备编号。
      </small>
      <Contribution
        key={value.share_code + '-' + value.rounds.map((r) => r.last_us).join('-')}
        value={value}
      />
      {value.command && (
        <details>
          <summary>查看复现命令与逐轮数据</summary>
          <pre>{markdown(value, en)}</pre>
        </details>
      )}
      <small role="status">{msg}</small>
      <details>
        <summary>二维码组件许可</summary>
        <pre>
          {qrNotice}
          {'\n\njsQR 1.4.0 · Apache-2.0\n'}
          {scanLicense}
        </pre>
      </details>
    </section>
  )
}
