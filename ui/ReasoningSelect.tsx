import type { ReasoningEffort } from './api'

const labels: Record<ReasoningEffort, string> = {
  none: '关闭',
  low: '低',
  medium: '中',
  high: '高',
  xhigh: '极高',
  max: '最高',
}

export function ReasoningSelect({ choices, value, onChange, agent = false }: {
  choices: ReasoningEffort[]
  value?: ReasoningEffort
  onChange: (value?: ReasoningEffort) => void
  agent?: boolean
}) {
  const toggle = choices.length === 2 && choices.includes('none') && choices.includes('high')
  return (
    <select
      aria-label="思考强度"
      title="思考强度"
      value={value ?? ''}
      onChange={(e) => onChange(choices.find((item) => item === e.target.value))}
    >
      <option value="">{agent ? '默认' : '模型默认'}</option>
      {choices.map((item) => (
        <option key={item} value={item}>
          {toggle && item === 'high' ? '开启' : labels[item]}
        </option>
      ))}
    </select>
  )
}
