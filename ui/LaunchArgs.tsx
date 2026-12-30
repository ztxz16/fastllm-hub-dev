import { useEffect, useEffectEvent, useId, useState } from 'react'
import { call, type LaunchOptions, type MediaOptions } from './api'
import { CopyButton } from './CopyButton'
import { launchFlags } from './launchResources'

type Tab = 'form' | 'resources' | 'args'
const tabs = { form: '启动配置', resources: '资源限制', args: '手填参数' } as const

export function useLaunchArgs<T extends LaunchOptions | MediaOptions>(
  id: string,
  options: T,
  apply: (value: T) => void,
  startWithResources: boolean,
  media = false,
) {
  const [tab, switchTo] = useState<Tab>(startWithResources ? 'resources' : 'form')
  const field = useId()
  const [text, setText] = useState('')
  const [pending, wait] = useState(false)
  const [error, fail] = useState('')
  const flags = launchFlags(options)
  const blocked = pending || !!error
  const parsed = useEffectEvent((value: T) => {
    apply(value)
    wait(false)
  })
  useEffect(() => {
    if (!pending) return
    const abort = new AbortController()
    const timer = setTimeout(async () => {
      try {
        const value = await call('launch.parse', { id, text }, abort.signal)
        if (!abort.signal.aborted) parsed(value as T)
      } catch (e) {
        if (abort.signal.aborted) return
        fail(String(e).replace(/^Error: /, ''))
        wait(false)
      }
    }, 180)
    return () => {
      clearTimeout(timer)
      abort.abort()
    }
  }, [id, text, pending])

  function select(next: Tab) {
    if (next === tab || blocked) return
    if (next === 'args') setText(flags)
    switchTo(next)
  }
  const picker = (
    <div className="lp-picker" role="group" aria-label="配置内容">
      {(Object.keys(tabs) as Tab[]).map((key) => (
        <button key={key} aria-pressed={tab === key} disabled={blocked && key !== tab} onClick={() => select(key)}>
          {tabs[key]}
        </button>
      ))}
    </div>
  )
  const portable = flags || (media ? '--devices auto' : '--profile speed')
  const example = media ? '--gpu-memory 36G\n--generate-only on' : '--context 128K\n--concurrency 2\n--prefix-cache on'
  const editor = tab === 'args' && (
    <div className="lp-args">
      <div className="lp-section">
        <label htmlFor={field}>启动参数</label>
        {!blocked && <CopyButton key={portable} value={portable} label="复制参数" manualFallback />}
      </div>
      <textarea
        id={field}
        aria-label="启动参数"
        spellCheck={false}
        autoCapitalize="off"
        autoComplete="off"
        rows={7}
        value={text}
        placeholder={example}
        onChange={(e) => {
          setText(e.target.value)
          fail('')
          wait(true)
        }}
      />
      {error ? (
        <div role="alert">
          {error}
          <button
            className="fh-text"
            onClick={() => {
              setText(flags)
              fail('')
            }}
          >
            撤销无效输入
          </button>
        </div>
      ) : (
        <small>
          {pending ? '正在校验参数…' : '在另一台机器上选好同款模型，粘贴参数即可，无需填写文件路径。'}
          {!pending && !!options.devices?.length && ' 已指定显卡，请核对接收方的 GPU 编号。'}
        </small>
      )}
      <details>
        <summary>参数示例</summary>
        <pre>{example}</pre>
        <small>
          参数用空格或换行分隔，留空使用自动设置。
          {media
            ? '可用 --devices 选卡，支持的模型可指定 --vae-precision 和 --parallel。'
            : '可粘贴此模型的 Hub 启动命令。服务端口由 Hub 管理。'}
        </small>
      </details>
    </div>
  )
  return { picker, editor, blocked, resources: tab === 'resources', select }
}
