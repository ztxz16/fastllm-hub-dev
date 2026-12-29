import { useEffect, useRef, useState } from 'react'
import { Check, CircleAlert, Copy } from 'lucide-react'

export function CopyButton({
  value,
  label,
  className = label ? 'fh-action' : 'fh-icon',
}: {
  value: string | (() => Promise<string>)
  label?: string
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
    }
    window.clearTimeout(timer.current)
    timer.current = window.setTimeout(() => setResult(''), 1700)
  }
  const status = result || label || '复制'
  return (
    <button type="button" className={className} title={status} aria-label={status} onClick={copy}>
      {result === '已复制' ? <Check /> : result ? <CircleAlert /> : <Copy />}
      {(label || result === '复制失败') && status}
    </button>
  )
}
