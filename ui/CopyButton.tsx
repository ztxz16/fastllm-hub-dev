import { useEffect, useRef, useState } from 'react'
import { Check, CircleAlert, Copy } from 'lucide-react'

export function CopyButton({
  value,
  label,
  manualFallback = false,
  className = label ? 'fh-action' : 'fh-icon',
}: {
  value: string | (() => Promise<string>)
  label?: string
  manualFallback?: boolean
  className?: string
}) {
  const [result, setResult] = useState('')
  const timer = useRef<number | undefined>(undefined)
  useEffect(() => () => window.clearTimeout(timer.current), [])

  async function copy() {
    try {
      await navigator.clipboard.writeText(typeof value === 'string' ? value : await value())
      setResult('已复制')
    } catch {
      setResult('复制失败')
      if (manualFallback && typeof value === 'string') {
        window.clearTimeout(timer.current)
        return
      }
    }
    window.clearTimeout(timer.current)
    timer.current = window.setTimeout(() => setResult(''), 1700)
  }
  const status = result || label || '复制'
  if (manualFallback && result === '复制失败' && typeof value === 'string') {
    return (
      <label className="fh-manual-copy">
        请手动{label || '复制'}
        <textarea
          readOnly
          autoFocus
          value={value}
          onFocus={(e) => e.target.select()}
          onClick={(e) => e.currentTarget.select()}
        />
      </label>
    )
  }
  return (
    <button type="button" className={className} title={status} aria-label={status} onClick={copy}>
      {result === '已复制' ? <Check /> : result ? <CircleAlert /> : <Copy />}
      {(label || result === '复制失败') && status}
    </button>
  )
}
