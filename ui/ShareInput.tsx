import { useEffect, useRef, useState } from 'react'
import { ImagePlus } from 'lucide-react'

export function ShareInput({
  text,
  change,
  image,
}: {
  text: string
  change: (value: string) => void
  image?: File
}) {
  const file = useRef<HTMLInputElement>(null)
  const latest = useRef(0)
  const [reading, setReading] = useState(false)
  const [message, setMessage] = useState('')
  useEffect(() => {
    if (image) void read(image)
    else setReading(false)
    return () => {
      latest.current++
    }
  }, [image])
  function input(value: string) {
    latest.current++
    setReading(false)
    setMessage('')
    change(value)
  }
  async function read(source?: File) {
    if (!source) return
    input('')
    const seq = latest.current
    setReading(true)
    try {
      const { scanShare } = await import('../vendor/fastllm-bench/render/scan.js')
      const code = await scanShare(source)
      if (seq === latest.current) change(code)
    } catch (err) {
      if (seq === latest.current)
        setMessage(
          err instanceof Error && !(err instanceof DOMException)
            ? err.message
            : '无法解码图片，请使用原图重试。',
        )
    } finally {
      if (seq === latest.current) setReading(false)
    }
  }
  return (
    <div
      className="fh-share-input"
      onPaste={(e) => {
        const image = Array.from(e.clipboardData.files).find((f) => f.type.startsWith('image/'))
        if (image) {
          e.preventDefault()
          void read(image)
        }
      }}
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes('Files')) e.preventDefault()
      }}
      onDrop={(e) => {
        if (e.dataTransfer.files.length) {
          e.preventDefault()
          void read(e.dataTransfer.files[0])
        }
      }}
    >
      <div className="fh-share-head">
        <label htmlFor="fh-share-text">配置码或分享链接</label>
        <input
          ref={file}
          type="file"
          accept="image/png,image/jpeg,image/webp"
          hidden
          onChange={(e) => {
            void read(e.target.files?.[0])
            e.target.value = ''
          }}
        />
        <button className="fh-text" onClick={() => file.current?.click()}>
          <ImagePlus size={16} />
          选择速度图
        </button>
      </div>
      <textarea
        id="fh-share-text"
        autoFocus={!text}
        maxLength={256}
        rows={3}
        spellCheck={false}
        placeholder="粘贴配置码、链接或速度图，也可以把图片拖到这里"
        value={text}
        onFocus={(e) => e.currentTarget.select()}
        onChange={(e) => input(e.target.value)}
      />
      {message ? (
        <span role="alert" className="fh-error">
          {message}
        </span>
      ) : (
        <small role="status">
          {reading ? '正在识别二维码…' : '图片只在本机识别。确认运行后才会下载或启动模型。'}
        </small>
      )}
    </div>
  )
}
